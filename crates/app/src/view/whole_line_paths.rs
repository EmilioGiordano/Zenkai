use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::harness::Harness;
use crate::actions;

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

// Columns A to F and rows 1 to 8 hold their own address in lower case: b3, e1, ...
fn lettered() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for column in "ABCDEF".chars() {
        for row in 1..=8 {
            let address = format!("{column}{row}");
            book.set_input(SHEET, at(&address), &address.to_lowercase())
                .unwrap();
        }
    }
    book
}

fn column_of(app: &mut Harness<'_>, column: char) -> Vec<String> {
    (1..=8)
        .map(|row| app.input(&format!("{column}{row}")))
        .collect()
}

fn row_of(app: &mut Harness<'_>, row: u32) -> Vec<String> {
    "ABCDEFGHIJ"
        .chars()
        .map(|column| app.input(&format!("{column}{row}")))
        .collect()
}

fn areas(app: &mut Harness<'_>) -> Vec<Range> {
    app.update(|workspace, cx| workspace.selected_areas(cx))
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn said(app: &mut Harness<'_>, text: impl ToString) -> bool {
    app.notice_texts().contains(&text.to_string())
}

fn make_read_only(app: &mut Harness<'_>) {
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
}

fn hidden_columns(app: &mut Harness<'_>) -> Vec<u16> {
    app.with_workbook(|workbook, sheet| {
        let mut hidden: Vec<u16> = workbook
            .sizes(sheet)
            .columns
            .iter()
            .filter(|span| span.width <= 0.0)
            .flat_map(|span| span.first.get()..=span.last.get())
            .collect();
        hidden.sort_unstable();
        hidden
    })
}

#[gpui_kit::test]
fn copy_of_several_whole_columns_pastes_them_side_by_side_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.press("ctrl-c");
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
    app.select("H1:H1");
    let depth = undo_depth(&mut app);
    app.press("ctrl-v");
    assert_eq!(column_of(&mut app, 'H')[..3], ["b1", "b2", "b3"]);
    assert_eq!(column_of(&mut app, 'I')[..3], ["c1", "c2", "c3"]);
    assert_eq!(column_of(&mut app, 'J')[..3], ["e1", "e2", "e3"]);
    assert_eq!(app.input("K1"), "");
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(row_of(&mut app, 1)[7..], ["", "", ""]);
}

#[gpui_kit::test]
fn copy_frames_each_merged_run_and_not_the_hull_around_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("E", "E"), &columns("B", "C"), &columns("C", "D")]);
    app.press("ctrl-c");
    let frames = app.update(|workspace, cx| workspace.grid.read(cx).marquee().to_vec());
    assert_eq!(frames, vec![range(&columns("B", "E"))]);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.press("ctrl-c");
    let frames = app.update(|workspace, cx| workspace.grid.read(cx).marquee().to_vec());
    assert_eq!(
        frames,
        vec![range(&columns("B", "C")), range(&columns("F", "F"))]
    );
}

#[gpui_kit::test]
fn paste_of_several_whole_lines_selects_the_pasted_block(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.press("ctrl-c");
    app.select("H1:H1");
    app.press("ctrl-v");
    assert_eq!(areas(&mut app), vec![range(&columns("H", "J"))]);
    let active = app.update(|workspace, cx| workspace.grid.read(cx).selection().active);
    assert_eq!(active, at("H1"));
    app.select_areas(&[&rows(5, 5), &rows(2, 3)]);
    app.press("ctrl-c");
    app.select("A11:A11");
    app.press("ctrl-v");
    assert_eq!(areas(&mut app), vec![range(&rows(11, 13))]);
}

#[gpui_kit::test]
fn copy_of_overlapping_and_touching_columns_copies_each_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "C"), &columns("C", "D"), &columns("D", "D")]);
    app.press("ctrl-c");
    app.select("H1:H1");
    app.press("ctrl-v");
    assert_eq!(row_of(&mut app, 1)[7..], ["b1", "c1", "d1"]);
    assert_eq!(app.input("K1"), "");
}

#[gpui_kit::test]
fn copy_of_several_whole_rows_stacks_them_in_sheet_order(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&rows(5, 5), &rows(2, 3)]);
    app.press("ctrl-c");
    app.select("A11:A11");
    app.press("ctrl-v");
    assert_eq!(
        row_of(&mut app, 11)[..6],
        ["a2", "b2", "c2", "d2", "e2", "f2"]
    );
    assert_eq!(
        row_of(&mut app, 12)[..6],
        ["a3", "b3", "c3", "d3", "e3", "f3"]
    );
    assert_eq!(
        row_of(&mut app, 13)[..6],
        ["a5", "b5", "c5", "d5", "e5", "f5"]
    );
    assert_eq!(row_of(&mut app, 14)[0], "");
}

#[gpui_kit::test]
fn copy_is_refused_for_a_column_with_a_row_and_for_areas_of_cells(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "B"), &rows(3, 3)]);
    app.press("ctrl-c");
    assert!(said(&mut app, t!("notice.multiple_selections")));
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_none()));
}

#[gpui_kit::test]
fn cut_is_refused_for_several_whole_columns(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "C"), &columns("E", "E")]);
    app.press("ctrl-x");
    assert!(said(&mut app, t!("notice.multiple_selections")));
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_none()));
    assert_eq!(column_of(&mut app, 'B')[0], "b1");
}

#[gpui_kit::test]
fn cut_of_one_range_of_whole_columns_works(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "C")]);
    app.press("ctrl-x");
    assert!(app.update(|workspace, _| workspace.clipboard_source.as_ref().is_some_and(|c| c.cut)));
    app.select("H1:H1");
    app.press("ctrl-v");
    assert_eq!(row_of(&mut app, 1)[7..9], ["b1", "c1"]);
    assert_eq!(row_of(&mut app, 1)[1..3], ["", ""]);
}

#[gpui_kit::test]
fn a_formula_that_reads_whole_columns_follows_their_cut(cx: &mut TestAppContext) {
    let mut book = lettered();
    book.set_input(SHEET, at("K1"), "=COUNTA(B:C)").unwrap();
    let mut app = Harness::open(cx, book);
    app.select_areas(&[&columns("B", "C")]);
    app.press("ctrl-x");
    app.select("H1:H1");
    app.press("ctrl-v");
    assert_eq!(app.input("K1"), "=COUNTA(H:I)");
    app.undo();
    assert_eq!(app.input("K1"), "=COUNTA(B:C)");
    assert_eq!(row_of(&mut app, 1)[1..3], ["b1", "c1"]);
}

#[gpui_kit::test]
fn paste_is_refused_when_the_target_is_several_whole_columns(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&columns("B", "B")]);
    app.press("ctrl-c");
    app.select_areas(&[&columns("D", "D"), &columns("F", "F")]);
    app.press("ctrl-v");
    assert!(said(&mut app, t!("notice.multiple_selections")));
    assert_eq!(column_of(&mut app, 'D')[0], "d1");
}

#[gpui_kit::test]
fn delete_clears_every_area_of_whole_columns_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.press("delete");
    for column in ['B', 'C', 'F'] {
        assert_eq!(column_of(&mut app, column), [""; 8], "{column}");
    }
    assert_eq!(column_of(&mut app, 'D')[0], "d1");
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(column_of(&mut app, 'F')[7], "f8");
    assert_eq!(column_of(&mut app, 'B')[0], "b1");
}

#[gpui_kit::test]
fn inserting_columns_before_each_run_shifts_the_later_area_and_is_one_undo_step(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.dispatch(actions::InsertColumns);
    assert_eq!(
        row_of(&mut app, 1),
        ["a1", "", "", "b1", "c1", "d1", "e1", "", "f1", ""]
    );
    assert_eq!(
        areas(&mut app),
        vec![range(&columns("B", "C")), range(&columns("H", "H"))]
    );
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(
        row_of(&mut app, 1)[..7],
        ["a1", "b1", "c1", "d1", "e1", "f1", ""]
    );
}

#[gpui_kit::test]
fn the_insert_shortcut_acts_on_every_area_of_whole_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&rows(2, 3), &rows(6, 6)]);
    app.press("ctrl-shift-=");
    let first_column = column_of(&mut app, 'A');
    assert_eq!(
        first_column,
        ["a1", "", "", "a2", "a3", "a4", "a5", ""],
        "{first_column:?}"
    );
    assert_eq!(app.input("A9"), "a6");
    assert_eq!(
        areas(&mut app),
        vec![range(&rows(2, 3)), range(&rows(8, 8))]
    );
}

#[gpui_kit::test]
fn deleting_columns_removes_every_merged_run_and_keeps_the_addresses_selected(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F"), &columns("C", "C")]);
    app.press("ctrl--");
    assert_eq!(row_of(&mut app, 1)[..4], ["a1", "d1", "e1", ""]);
    assert_eq!(
        areas(&mut app),
        vec![
            range(&columns("B", "C")),
            range(&columns("F", "F")),
            range(&columns("C", "C"))
        ]
    );
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(
        row_of(&mut app, 1)[..6],
        ["a1", "b1", "c1", "d1", "e1", "f1"]
    );
}

#[gpui_kit::test]
fn deleting_rows_removes_every_run_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&[&rows(2, 3), &rows(6, 6)]);
    app.dispatch(actions::DeleteRows);
    assert_eq!(
        column_of(&mut app, 'A'),
        ["a1", "a4", "a5", "a7", "a8", "", "", ""]
    );
    app.undo();
    assert_eq!(column_of(&mut app, 'A')[5], "a6");
}

#[gpui_kit::test]
fn inserting_or_deleting_the_other_axis_shows_the_whole_lines_card(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.dispatch(actions::InsertRows);
    app.dispatch(actions::DeleteRows);
    assert!(said(&mut app, t!("notice.select_rows_or_columns")));
    assert_eq!(
        row_of(&mut app, 1)[..6],
        ["a1", "b1", "c1", "d1", "e1", "f1"]
    );
    assert_eq!(undo_depth(&mut app), depth);
}

fn assert_insert_and_delete_refused_with_card_a(cx: &mut TestAppContext, selection: &[&str]) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(selection);
    app.press("ctrl-shift-=");
    assert!(said(&mut app, t!("notice.multiple_selections")));
    app.press("ctrl--");
    app.dispatch(actions::InsertColumns);
    app.dispatch(actions::DeleteColumns);
    app.dispatch(actions::InsertRows);
    app.dispatch(actions::DeleteRows);
    assert_eq!(
        row_of(&mut app, 1)[..6],
        ["a1", "b1", "c1", "d1", "e1", "f1"]
    );
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn a_column_with_a_row_refuses_insert_and_delete_with_card_a(cx: &mut TestAppContext) {
    assert_insert_and_delete_refused_with_card_a(cx, &[&columns("B", "B"), &rows(3, 3)]);
}

#[gpui_kit::test]
fn areas_of_cells_refuse_insert_and_delete_with_card_a(cx: &mut TestAppContext) {
    assert_insert_and_delete_refused_with_card_a(cx, &["A1:B2", "D1:E2"]);
}

#[gpui_kit::test]
fn hide_and_unhide_columns_reach_every_area_and_each_is_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.press("ctrl-0");
    assert_eq!(hidden_columns(&mut app), [1, 2, 5]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.press("ctrl-)");
    assert_eq!(hidden_columns(&mut app), Vec::<u16>::new());
    assert_eq!(undo_depth(&mut app), depth + 2);
    app.undo();
    assert_eq!(hidden_columns(&mut app), [1, 2, 5]);
}

#[gpui_kit::test]
fn hiding_a_column_with_a_row_hides_nothing_and_shows_the_hide_all_card(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "B"), &rows(3, 3)]);
    app.dispatch(actions::HideRows);
    app.dispatch(actions::HideColumns);
    assert!(said(&mut app, t!("notice.cannot_hide_everything")));
    assert_eq!(hidden_columns(&mut app), Vec::<u16>::new());
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn a_read_only_workbook_refuses_every_edit_on_several_whole_lines(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    make_read_only(&mut app);
    let depth = undo_depth(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.press("ctrl-x");
    assert!(said(&mut app, t!("notice.read_only_refused")));
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_none()));
    app.press("delete");
    assert_untouched(&mut app, depth);
    app.dispatch(actions::InsertColumns);
    assert_untouched(&mut app, depth);
    app.dispatch(actions::DeleteColumns);
    assert_untouched(&mut app, depth);
    app.dispatch(actions::HideColumns);
    assert_untouched(&mut app, depth);
    app.press("ctrl-shift-=");
    assert_untouched(&mut app, depth);
}

fn assert_untouched(app: &mut Harness<'_>, depth: usize) {
    assert!(said(app, t!("notice.read_only_refused")));
    assert_eq!(row_of(app, 1)[..6], ["a1", "b1", "c1", "d1", "e1", "f1"]);
    assert_eq!(hidden_columns(app), Vec::<u16>::new());
    assert_eq!(undo_depth(app), depth);
}

#[gpui_kit::test]
fn a_read_only_workbook_still_copies_several_whole_columns(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lettered());
    make_read_only(&mut app);
    app.select_areas(&[&columns("B", "C"), &columns("F", "F")]);
    app.press("ctrl-c");
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
}

fn numbers() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("B1", "1"),
        ("B2", "2"),
        ("B3", "3"),
        ("E1", "10"),
        ("E2", "20"),
        ("E3", "x"),
        ("A3", "100"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn totals(app: &mut Harness<'_>) -> Option<(u64, f64)> {
    app.update(|workspace, _| workspace.stats.map(|stats| (stats.count, stats.sum)))
}

#[gpui_kit::test]
fn the_status_bar_totals_cover_every_area(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select_areas(&[&columns("B", "B"), &columns("E", "E")]);
    assert_eq!(totals(&mut app), Some((6, 36.0)));
    app.select_areas(&["B1:B3", "E1:E2"]);
    assert_eq!(totals(&mut app), Some((5, 36.0)));
}

#[gpui_kit::test]
fn the_status_bar_counts_a_cell_once_for_each_area_holding_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select_areas(&[&columns("A", "A"), &rows(3, 3)]);
    assert_eq!(totals(&mut app), Some((4, 203.0)));
}

#[gpui_kit::test]
fn ctrl_space_selects_the_whole_columns_of_every_area_and_shift_right_keeps_one(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&["B2:C3", "E4:E5"]);
    app.press("ctrl-space");
    assert_eq!(
        areas(&mut app),
        vec![range(&columns("B", "C")), range(&columns("E", "E"))]
    );
    app.press("shift-right");
    assert_eq!(areas(&mut app), vec![range(&columns("B", "D"))]);
}

#[gpui_kit::test]
fn shift_space_selects_the_whole_rows_of_every_area_and_shift_down_keeps_one(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, lettered());
    app.select_areas(&["B2:C3", "E6:E6"]);
    app.press("shift-space");
    assert_eq!(
        areas(&mut app),
        vec![range(&rows(2, 3)), range(&rows(6, 6))]
    );
    app.press("shift-down");
    assert_eq!(areas(&mut app), vec![range(&rows(2, 4))]);
}

#[gpui_kit::test]
fn the_visible_cells_of_a_column_paste_at_any_row(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "one"),
        ("A2", "two"),
        ("A3", "hidden"),
        ("A5", "five"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book.set_rows_hidden(SHEET, range("A3:A4"), true).unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1:A1048576");
    app.dispatch(actions::SelectVisibleCells);
    app.press("ctrl-c");
    app.select("C7");
    app.press("ctrl-v");
    let pasted = ["C7", "C8", "C9", "C10"].map(|cell| app.input(cell));
    assert_eq!(pasted, ["one", "two", "five", ""]);
    let selected = app.update(|workspace, cx| workspace.selected_areas(cx));
    assert_eq!(selected, [range("C7:C9")]);
}
