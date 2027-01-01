use std::path::Path;

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{DataValidation, DataValidationRule, Workbook as Source};
use zenkai_engine::{Engine, Operation, SaveTarget, Unsupported, Workbook, open_xlsx};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::filter::list_state::Outcome;
use crate::internal_clip::special::Content;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn columns(first: &str, last: &str) -> String {
    format!("{first}1:{last}1048576")
}

fn rows(first: u32, last: u32) -> String {
    format!("A{first}:XFD{last}")
}

fn column(name: &str) -> ColIdx {
    at(&format!("{name}1")).col
}

// A1:F8 hold their own address in lower case, A9 a hyperlink and B9 a validation the file
// carries outside the model; G2 is ignored as a number stored as text, G is widened and D
// is hidden.
fn carried_book(dir: &Path, far_right: bool) -> Workbook {
    let path = dir.join("source.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (col, name) in ('A'..='F').enumerate() {
        for row in 1..=8u32 {
            let col = u16::try_from(col).unwrap();
            sheet
                .write_string(row - 1, col, format!("{name}{row}").to_lowercase())
                .unwrap();
        }
    }
    sheet.write_string(1, 6, "42").unwrap();
    sheet.write_url(8, 0, "https://example.com").unwrap();
    let rule = DataValidation::new().allow_whole_number(DataValidationRule::Between(1, 9));
    sheet.add_data_validation(8, 1, 8, 1, &rule).unwrap();
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.ignore_number_text(SHEET, &[at("G2")], true).unwrap();
    book.set_column_width(SHEET, column("G"), 120.0).unwrap();
    book.set_columns_hidden(SHEET, range("D1:D1"), true)
        .unwrap();
    if far_right {
        book.set_input(SHEET, at("XFC1"), "edge").unwrap();
    }
    book
}

fn row_one(app: &mut Harness<'_>) -> Vec<String> {
    "ABCDEFGHIJ"
        .chars()
        .map(|name| app.input(&format!("{name}1")))
        .collect()
}

fn width_of(app: &mut Harness<'_>, name: &str) -> Option<f32> {
    let col = column(name);
    app.with_workbook(|workbook, sheet| {
        workbook
            .sizes(sheet)
            .columns
            .iter()
            .find(|span| span.first <= col && col <= span.last)
            .map(|span| span.width)
    })
}

fn ignored(app: &mut Harness<'_>, a1: &str) -> bool {
    app.with_workbook(|workbook, sheet| workbook.number_text_ignored(sheet, at(a1)))
}

fn dropped_by_a_save(app: &mut Harness<'_>, dir: &Path) -> Vec<Unsupported> {
    let target = dir.join("saved.xlsx");
    app.with_workbook(|workbook, _| {
        workbook
            .save_snapshot(&target, SaveTarget::Document)
            .unwrap()
            .dropped()
            .to_vec()
    })
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn areas(app: &mut Harness<'_>) -> Vec<Range> {
    app.update(|workspace, cx| workspace.selected_areas(cx))
}

fn frames(app: &mut Harness<'_>) -> Vec<Range> {
    app.update(|workspace, cx| workspace.grid.read(cx).marquee().to_vec())
}

const UNTOUCHED: [&str; 10] = ["a1", "b1", "c1", "d1", "e1", "f1", "", "", "", ""];

fn assert_as_opened(app: &mut Harness<'_>, dir: &Path, widened: Option<f32>) {
    assert_eq!(row_one(app), UNTOUCHED);
    assert_eq!(width_of(app, "G"), widened);
    assert_eq!(width_of(app, "D").map(|width| width <= 0.0), Some(true));
    assert!(ignored(app, "G2"));
    assert_eq!(dropped_by_a_save(app, dir), []);
}

#[gpui_kit::test]
fn undoing_an_insert_over_several_runs_restores_values_sizes_ignores_and_carried_elements(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Harness::open(cx, carried_book(dir.path(), false));
    let widened = width_of(&mut app, "G");
    assert!(widened.is_some());
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(app.input("H1"), "e1");
    assert!(ignored(&mut app, "J2"));
    assert_eq!(width_of(&mut app, "J"), widened);
    assert!(dropped_by_a_save(&mut app, dir.path()).contains(&Unsupported::Hyperlinks));
    app.undo();
    assert_as_opened(&mut app, dir.path(), widened);
    assert!(!ignored(&mut app, "J2"));
}

#[gpui_kit::test]
fn undoing_a_delete_over_several_runs_restores_values_sizes_ignores_and_carried_elements(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Harness::open(cx, carried_book(dir.path(), false));
    let widened = width_of(&mut app, "G");
    app.select_areas(&[&rows(3, 4), &rows(6, 6)]);
    app.dispatch(actions::DeleteRows);
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.dispatch(actions::DeleteColumns);
    assert_eq!(row_one(&mut app)[..3], ["a1", "d1", "f1"]);
    assert!(ignored(&mut app, "D2"));
    app.undo();
    assert_eq!(app.input("A3"), "a5");
    assert!(ignored(&mut app, "G2"));
    app.undo();
    assert_as_opened(&mut app, dir.path(), widened);
    assert_eq!(app.input("A6"), "a6");
}

// The run past E goes first and fits; the one before B would push XFC1 off the sheet.
#[gpui_kit::test]
fn an_insert_refused_half_way_takes_back_every_run_and_keeps_the_selection(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Harness::open(cx, carried_book(dir.path(), true));
    let widened = width_of(&mut app, "G");
    let depth = undo_depth(&mut app);
    let selected = [columns("B", "C"), columns("E", "E")];
    app.select_areas(&[&selected[0], &selected[1]]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(app.input("XFC1"), "edge");
    assert_as_opened(&mut app, dir.path(), widened);
    assert_eq!(
        areas(&mut app),
        vec![range(&selected[0]), range(&selected[1])]
    );
}

// Columns A to F and rows 1 to 8 hold their own address in lower case.
fn lettered() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for name in "ABCDEF".chars() {
        for row in 1..=8 {
            let address = format!("{name}{row}");
            book.set_input(SHEET, at(&address), &address.to_lowercase())
                .unwrap();
        }
    }
    book
}

fn copy_columns_b_c_and_e(app: &mut Harness<'_>) {
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.press("ctrl-c");
}

fn assert_pasted_at_h2(app: &mut Harness<'_>) {
    let row = |app: &mut Harness<'_>, number: u32| -> Vec<String> {
        ["H", "I", "J", "K"]
            .iter()
            .map(|name| app.input(&format!("{name}{number}")))
            .collect()
    };
    assert_eq!(row(app, 2), ["b1", "c1", "e1", ""]);
    assert_eq!(row(app, 9), ["b8", "c8", "e8", ""]);
    assert_eq!(row(app, 10), ["", "", "", ""]);
    assert_eq!(app.input("G2"), "");
}

#[gpui_kit::test]
fn paste_values_of_several_whole_columns_lands_side_by_side_at_the_active_cell(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.select("H2:H2");
    app.press("ctrl-shift-v");
    assert_pasted_at_h2(&mut app);
    assert_eq!(areas(&mut app), vec![range("H2:J9")]);
}

fn paste_special(app: &mut Harness<'_>, content: Content, operation: Operation) {
    app.dispatch(actions::PasteSpecial);
    app.update_in_window(|workspace, window, cx| {
        if let Some(dialog) = workspace.paste_special.as_mut() {
            dialog.state.pick(content);
            dialog.state.pick_operation(operation);
        }
        workspace.apply_paste_special(window, cx);
    });
    app.settle();
}

#[gpui_kit::test]
fn paste_special_values_of_several_whole_columns_lands_side_by_side_at_the_active_cell(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.select("H2:H2");
    paste_special(&mut app, Content::Values, Operation::None);
    assert_pasted_at_h2(&mut app);
}

#[gpui_kit::test]
fn paste_special_values_of_several_whole_rows_stacks_them_at_the_active_cell(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&rows(5, 5), &rows(2, 3)]);
    app.press("ctrl-c");
    app.select("B11:B11");
    paste_special(&mut app, Content::Values, Operation::None);
    assert_eq!(
        ["B11", "C11", "B12", "B13", "G13", "B14"].map(|a1| app.input(a1)),
        ["a2", "b2", "a3", "a5", "f5", ""]
    );
}

#[gpui_kit::test]
fn paste_special_add_of_several_whole_columns_adds_only_the_used_cells(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("B1", "1"),
        ("B2", "2"),
        ("B3", "3"),
        ("E1", "10"),
        ("E2", "20"),
        ("E3", "30"),
        ("H2", "1000"),
        ("H40", "5"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select_areas(&[&columns("B", "B"), &columns("E", "E")]);
    app.press("ctrl-c");
    app.select("H2:H2");
    paste_special(&mut app, Content::Values, Operation::Add);
    assert_eq!(
        ["H2", "H3", "H4", "I2", "I4", "H40"].map(|a1| app.input(a1)),
        ["1001", "2", "3", "10", "30", "5"]
    );
}

#[gpui_kit::test]
fn paste_special_add_over_cells_an_array_fills_changes_nothing_and_says_so(
    cx: &mut TestAppContext,
) {
    for (content, target) in [
        (Content::All, "A1:A3"),
        (Content::All, "A2:A3"),
        (Content::Values, "A2:A2"),
    ] {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, at("A1"), "=SEQUENCE(3)").unwrap();
        book.set_input(SHEET, at("C1"), "10").unwrap();
        let mut app = Harness::open(cx, book);
        let depth = undo_depth(&mut app);
        app.select("C1:C1");
        app.press("ctrl-c");
        app.select(target);
        paste_special(&mut app, content, Operation::Add);
        assert_eq!(
            app.notice_texts(),
            [t!("notice.array_cells_kept")],
            "{target}"
        );
        assert_eq!(
            ["A1", "A2", "A3"].map(|a1| app.input(a1)),
            ["=SEQUENCE(3)", "2", "3"],
            "{target}"
        );
        assert_eq!(undo_depth(&mut app), depth, "{target}");
        assert!(app.update(|workspace, _| workspace.paste_run.is_none()));
        assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
    }
}

#[gpui_kit::test]
fn a_copy_finished_after_a_sheet_switch_keeps_the_clip_without_frames_on_the_new_sheet(
    cx: &mut TestAppContext,
) {
    let mut book = lettered();
    let second = book.add_sheet().unwrap();
    let mut app = Harness::open(cx, book);
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.dispatch_unsettled(actions::Copy);
    app.update_in(|workspace, window, cx| workspace.switch_sheet(second, window, cx));
    app.settle();
    assert_eq!(
        app.update(|workspace, _| workspace.active_sheet()),
        Some(second)
    );
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
    assert_eq!(frames(&mut app), []);
}

#[gpui_kit::test]
fn a_paste_refused_in_a_read_only_workbook_keeps_the_frames_and_the_selection(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
    app.select("H2:H2");
    let copied = vec![range(&columns("B", "C")), range(&columns("E", "E"))];
    for keys in ["ctrl-v", "ctrl-shift-v"] {
        app.press(keys);
        assert!(
            app.notice_texts()
                .contains(&t!("notice.read_only_refused").to_string())
        );
        assert_eq!(frames(&mut app), copied, "{keys}");
        assert_eq!(areas(&mut app), vec![range("H2:H2")], "{keys}");
        assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
        assert_eq!(app.input("H2"), "");
    }
}

#[gpui_kit::test]
fn paste_special_of_whole_columns_over_whole_columns_lands_once_at_their_start(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.select_areas(&[&columns("H", "M")]);
    paste_special(&mut app, Content::Values, Operation::None);
    assert_eq!(
        ["H1", "I1", "J1", "J8", "K1", "H9", "M1"].map(|a1| app.input(a1)),
        ["b1", "c1", "e1", "e8", "", "", ""]
    );
}

// Measured in Excel: the blank cells of a whole column clear too, and the formats stay.
#[gpui_kit::test]
fn the_values_of_a_whole_column_clear_what_is_below_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select("F3:F8");
    app.dispatch(actions::ClearContents);
    for from_the_dialog in [false, true] {
        app.select(&columns("F", "F"));
        app.press("ctrl-c");
        app.select("B1:B1");
        let depth = undo_depth(&mut app);
        if from_the_dialog {
            paste_special(&mut app, Content::Values, Operation::None);
        } else {
            app.press("ctrl-shift-v");
        }
        assert_eq!(
            ["B1", "B2", "B3", "B8", "A8", "C8"].map(|a1| app.input(a1)),
            ["f1", "f2", "", "", "a8", "c8"]
        );
        assert_eq!(undo_depth(&mut app), depth + 1);
        app.undo();
        assert_eq!(app.input("B8"), "b8");
    }
}

fn assert_refused_keeping_the_copy(app: &mut Harness<'_>, depth: usize, what: &str) {
    assert!(
        app.notice_texts()
            .contains(&t!("notice.read_only_refused").to_string()),
        "{what}"
    );
    let copied = vec![range(&columns("B", "C")), range(&columns("E", "E"))];
    assert_eq!(frames(app), copied, "{what}");
    assert!(
        app.update(|workspace, _| workspace.clipboard_source.is_some()),
        "{what}"
    );
    assert_eq!(app.input("B1"), "b1", "{what}");
    assert_eq!(
        app.with_workbook(|book, _| book.undo_depth()),
        depth,
        "{what}"
    );
}

#[gpui_kit::test]
fn an_edit_refused_in_a_read_only_workbook_keeps_the_frames_and_the_clip(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
    let depth = app.with_workbook(|book, _| book.undo_depth());
    for several in [true, false] {
        if several {
            app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
        } else {
            app.select_areas(&[&columns("B", "C")]);
        }
        app.dispatch(actions::InsertColumns);
        assert_refused_keeping_the_copy(&mut app, depth, "insert");
        app.dispatch(actions::DeleteColumns);
        assert_refused_keeping_the_copy(&mut app, depth, "delete");
        app.dispatch(actions::HideColumns);
        assert_refused_keeping_the_copy(&mut app, depth, "hide");
        app.dispatch(actions::UnhideColumns);
        assert_refused_keeping_the_copy(&mut app, depth, "unhide");
    }
    app.select_areas(&[&rows(2, 3)]);
    app.dispatch(actions::InsertRows);
    assert_refused_keeping_the_copy(&mut app, depth, "insert rows");
    app.dispatch(actions::HideRows);
    assert_refused_keeping_the_copy(&mut app, depth, "hide rows");
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.dispatch(actions::RotateUp);
    assert_refused_keeping_the_copy(&mut app, depth, "rotate");
    app.update_in_window(|workspace, window, cx| {
        let column = ColIdx::default();
        workspace.apply_filter(SHEET, column, Outcome::Clear, window, cx)
    });
    assert_refused_keeping_the_copy(&mut app, depth, "filter");
}

#[gpui_kit::test]
fn the_read_only_notice_wins_over_the_shape_refusals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
    let read_only = t!("notice.read_only_refused").to_string();
    app.select_areas(&[&columns("B", "B"), &rows(3, 3)]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(app.notice_texts().first(), Some(&read_only), "insert");
    app.dispatch(actions::DeleteRows);
    assert_eq!(app.notice_texts().first(), Some(&read_only), "delete");
    app.dispatch(actions::HideColumns);
    assert_eq!(app.notice_texts().first(), Some(&read_only), "hide");
    app.press("ctrl-v");
    assert_eq!(app.notice_texts().first(), Some(&read_only), "paste");
}

#[gpui_kit::test]
fn the_insert_and_delete_keys_say_only_that_a_workbook_is_read_only(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    let depth = undo_depth(&mut app);
    let selections = [
        vec!["B2:C3".to_string()],
        vec!["B2:B3".to_string(), "D2:D3".to_string()],
        vec![columns("B", "B"), rows(3, 3)],
        vec![columns("B", "B")],
    ];
    let mut presses = 0;
    for areas in &selections {
        let areas: Vec<&str> = areas.iter().map(String::as_str).collect();
        app.select_areas(&areas);
        for keys in ["ctrl--", "ctrl-shift-="] {
            app.press(keys);
            presses += 1;
            assert_eq!(
                app.notice_texts(),
                vec![t!("notice.read_only_refused"); presses],
                "{keys} {areas:?}"
            );
        }
    }
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn a_refused_paste_special_keeps_the_cut_and_its_frame(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select("B2:B3");
    app.press("ctrl-x");
    app.select("H2:H2");
    let depth = undo_depth(&mut app);
    let set_read_only = |app: &mut Harness<'_>, read_only: bool| {
        app.update(|workspace, _| {
            workspace.documents.active_mut().unwrap().read_only = read_only;
        });
    };

    app.dispatch(actions::PasteSpecial);
    set_read_only(&mut app, true);
    app.dispatch(actions::ApplyPasteSpecial);
    assert_eq!(app.notice_texts(), [t!("notice.read_only_refused")]);
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(frames(&mut app), [range("B2:B3")]);
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));

    set_read_only(&mut app, false);
    app.press("ctrl-v");
    assert_eq!(
        ["H2", "H3", "B2", "B3"].map(|a1| app.input(a1)),
        ["b2", "b3", "", ""]
    );
    assert!(frames(&mut app).is_empty());
}

#[gpui_kit::test]
fn paste_of_whole_columns_away_from_row_one_is_refused_and_keeps_the_copy(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    let depth = app.with_workbook(|book, _| book.undo_depth());
    app.select("H2:H2");
    app.press("ctrl-v");
    assert!(
        app.notice_texts()
            .contains(&t!("notice.paste_past_sheet_edge").to_string())
    );
    assert_eq!(app.input("H2"), "");
    assert_eq!(app.with_workbook(|book, _| book.undo_depth()), depth);
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
    assert_eq!(frames(&mut app).len(), 2);
    app.select("H1:H1");
    app.press("ctrl-v");
    assert_eq!(app.input("H1"), "b1");
}

#[gpui_kit::test]
fn paste_special_is_refused_at_open_in_a_read_only_workbook(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    copy_columns_b_c_and_e(&mut app);
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
    app.select("H2:H2");
    app.dispatch(actions::PasteSpecial);
    assert!(app.update(|workspace, _| workspace.paste_special.is_none()));
    assert!(
        app.notice_texts()
            .contains(&t!("notice.read_only_refused").to_string())
    );
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
}

#[gpui_kit::test]
fn the_whole_sheet_among_the_areas_shows_the_whole_lines_card(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&["A1:XFD1048576", &columns("B", "B")]);
    app.dispatch(actions::InsertColumns);
    assert!(
        app.notice_texts()
            .contains(&t!("notice.select_rows_or_columns").to_string())
    );
    assert_eq!(undo_depth(&mut app), depth);
}
