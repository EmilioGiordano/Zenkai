// Issue 804: only the cells that an edit of the user writes leave the review, and they do even when
// they are left as the agent wrote them.
use gpui_kit::{Action, ClipboardItem, TestAppContext};
use zenkai_engine::{Engine, Operation, Workbook};
use zenkai_i18n::t;
use zenkai_types::SheetId;

use super::agent_review_moves::{
    SHEET, agent_writes, at, filtered, inputs, marked, opened, reject_all,
};
use super::calm_panels_paths::focus_grid;
use super::harness::Harness;
use crate::actions::{
    ApplyPasteSpecial, AutoSum, Copy, Cut, InsertDate, Paste, PasteSpecial, PasteValues,
};
use crate::internal_clip::special::Content;

// An agent wrote `x` over 2, 3 and 4 in A2:A4, and a filter hides row 3.
fn a_hidden_change_between_two(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = filtered(5, |row| row == 3);
    book.set_input(SHEET, at("D1"), "x").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A2", &["x", "x", "x"]);
    assert_eq!(marked(&mut app), ["A2", "A3", "A4"]);
    app
}

fn assert_only_the_hidden_change_is_rejected(app: &mut Harness<'_>, written: &str) {
    assert_eq!(marked(app), ["A3"]);
    reject_all(app);
    assert_eq!(inputs(app, ["A2", "A3", "A4"]), [written, "3", written]);
    assert!(marked(app).is_empty());
}

#[gpui_kit::test]
fn deleting_over_a_hidden_row_keeps_its_change_in_the_review(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.select("A2:A4");
    focus_grid(&mut app);
    app.press("delete");
    assert_eq!(inputs(&mut app, ["A2", "A3", "A4"]), ["", "x", ""]);
    assert_only_the_hidden_change_is_rejected(&mut app, "");
}

#[gpui_kit::test]
fn deleting_several_areas_keeps_the_hidden_change_in_the_review(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.select_areas(&["A2:A3", "A3:A4"]);
    focus_grid(&mut app);
    app.press("delete");
    assert_only_the_hidden_change_is_rejected(&mut app, "");
}

#[gpui_kit::test]
fn entering_in_every_selected_cell_keeps_the_hidden_change_in_the_review(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.select("A2:A4");
    app.commit_to_selection("x");
    assert_only_the_hidden_change_is_rejected(&mut app, "x");
}

#[gpui_kit::test]
fn typing_in_a_hidden_cell_settles_its_change(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.commit_text(SHEET, at("A3"), "x".to_string(), window, cx));
    });
    assert_eq!(marked(&mut app), ["A2", "A4"]);
}

#[gpui_kit::test]
fn a_value_of_another_program_pasted_over_a_hidden_row_keeps_its_change(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("x".to_string())));
    app.select("A2:A4");
    app.dispatch(Paste);
    assert_only_the_hidden_change_is_rejected(&mut app, "x");
}

#[gpui_kit::test]
fn a_copied_cell_pasted_over_a_hidden_row_keeps_its_change(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.select("D1");
    app.dispatch(Copy);
    app.select("A2:A4");
    app.dispatch(Paste);
    assert_only_the_hidden_change_is_rejected(&mut app, "x");
}

#[gpui_kit::test]
fn a_value_pasted_over_a_hidden_row_keeps_its_change(cx: &mut TestAppContext) {
    let mut app = a_hidden_change_between_two(cx);
    app.select("D1");
    app.dispatch(Copy);
    app.select("A2:A4");
    app.dispatch(PasteValues);
    assert_only_the_hidden_change_is_rejected(&mut app, "x");
}

// An agent wrote `written` over 1, 2 and 3 in A1:A3, and C1:C3 holds `copied`, on the clipboard.
fn copied_beside_a_write<'a>(
    cx: &'a mut TestAppContext,
    copied: [&str; 3],
    written: [&str; 3],
) -> Harness<'a> {
    let mut book = Workbook::new_empty().unwrap();
    for (row, text) in (1..).zip(copied) {
        book.set_input(SHEET, at(&format!("A{row}")), &row.to_string())
            .unwrap();
        book.set_input(SHEET, at(&format!("C{row}")), text).unwrap();
    }
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &written);
    assert_eq!(marked(&mut app), ["A1", "A2", "A3"]);
    app.select("C1:C3");
    app.dispatch(Copy);
    app.select("A1");
    app.dispatch(PasteSpecial);
    app
}

fn assert_skipped_blanks_keep_their_change(cx: &mut TestAppContext, content: Content) {
    let mut app = copied_beside_a_write(cx, ["x", "", "x"], ["x", "x", "x"]);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special(content, window, cx);
        workspace.click_paste_special_skip_blanks(window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(marked(&mut app), ["A2"]);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["x", "2", "x"]);
}

#[gpui_kit::test]
fn a_cell_that_skip_blanks_leaves_alone_stays_in_the_review(cx: &mut TestAppContext) {
    assert_skipped_blanks_keep_their_change(cx, Content::All);
}

#[gpui_kit::test]
fn a_cell_that_skip_blanks_leaves_alone_with_values_stays_in_the_review(cx: &mut TestAppContext) {
    assert_skipped_blanks_keep_their_change(cx, Content::Values);
}

#[gpui_kit::test]
fn a_blank_pasted_over_a_cell_the_agent_emptied_settles_it(cx: &mut TestAppContext) {
    let mut app = copied_beside_a_write(cx, ["x", "", "x"], ["x", "", "x"]);
    app.dispatch(ApplyPasteSpecial);
    assert!(marked(&mut app).is_empty());
}

#[gpui_kit::test]
fn pasting_the_values_that_the_agent_wrote_settles_them(cx: &mut TestAppContext) {
    let mut app = copied_beside_a_write(cx, ["x", "", "x"], ["x", "", "x"]);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special(Content::Values, window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert!(marked(&mut app).is_empty());
}

#[gpui_kit::test]
fn a_text_that_an_operation_leaves_alone_stays_in_the_review(cx: &mut TestAppContext) {
    let mut app = copied_beside_a_write(cx, ["5", "5", "5"], ["10", "x", "20"]);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special_operation(Operation::Add, window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(marked(&mut app), ["A2"]);
    reject_all(&mut app);
    assert_eq!(inputs(&mut app, ["A1", "A2", "A3"]), ["15", "2", "25"]);
}

#[gpui_kit::test]
fn pasting_only_formats_over_a_change_keeps_it_in_the_review(cx: &mut TestAppContext) {
    let mut app = copied_beside_a_write(cx, ["x", "x", "x"], ["x", "x", "x"]);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special(Content::Formats, window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(marked(&mut app), ["A1", "A2", "A3"]);
}

#[gpui_kit::test]
fn a_tiled_paste_of_what_the_agent_wrote_settles_it(cx: &mut TestAppContext) {
    let mut app = copied_beside_a_write(cx, ["x", "", ""], ["x", "x", "x"]);
    app.press("escape");
    assert!(app.update(|workspace, _| workspace.paste_special.is_none()));
    app.select("C1");
    app.dispatch(Copy);
    app.select("A1:A3");
    app.dispatch(Paste);
    assert!(marked(&mut app).is_empty());
}

// C1 is the only cell with contents of the second sheet, copied from there down to C3.
fn copied_past_the_used_area<'a>(cx: &'a mut TestAppContext, copy: impl Action) -> Harness<'a> {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(
        SHEET,
        at("A1"),
        &["1", "2", "3"].map(|text| vec![text.to_string()]),
    )
    .unwrap();
    book.add_sheet().unwrap();
    book.set_input(SheetId(1), at("C1"), "x").unwrap();
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A1", &["x", "x", "x"]);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.show_sheet(SheetId(1), window, cx));
    });
    app.select("C1:C3");
    app.dispatch(copy);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.show_sheet(SHEET, window, cx));
    });
    app.select("A1");
    app
}

// Measured in Excel: the blank cells of a copy and of a cut clear what they land on.
fn assert_all_are_settled(app: &mut Harness<'_>) {
    assert_eq!(inputs(app, ["A1", "A2", "A3"]), ["x", "", ""]);
    assert!(marked(app).is_empty());
}

#[gpui_kit::test]
fn a_paste_settles_what_the_blank_cells_of_the_copy_clear(cx: &mut TestAppContext) {
    let mut app = copied_past_the_used_area(cx, Copy);
    app.dispatch(Paste);
    assert_all_are_settled(&mut app);
}

#[gpui_kit::test]
fn a_cut_settles_what_its_blank_cells_clear(cx: &mut TestAppContext) {
    let mut app = copied_past_the_used_area(cx, Cut);
    app.dispatch(PasteSpecial);
    app.dispatch(ApplyPasteSpecial);
    assert_all_are_settled(&mut app);
}

// F1 and F2 are the only cells with contents of the second sheet. An agent wrote `x` over 4, 5
// and 6 in A4:A6 of the first one, and a filter hides row 5.
fn assert_values_of_a_column_are_refused_over_a_hidden_row(
    cx: &mut TestAppContext,
    paste: impl FnOnce(&mut Harness<'_>),
) {
    let mut book = filtered(6, |row| row == 5);
    book.add_sheet().unwrap();
    for cell in ["F1", "F2"] {
        book.set_input(SheetId(1), at(cell), "f").unwrap();
    }
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A4", &["x", "x", "x"]);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.show_sheet(SheetId(1), window, cx));
    });
    app.select("F1:F1048576");
    app.dispatch(Copy);
    app.update_in_window(|workspace, window, cx| {
        assert!(workspace.show_sheet(SHEET, window, cx));
    });
    app.select("A1");
    let depth = app.with_workbook(|workbook, _| workbook.undo_depth());
    paste(&mut app);
    assert!(
        app.notice_texts()
            .contains(&t!("filter.paste_refused").to_string())
    );
    assert_eq!(
        inputs(&mut app, ["A1", "A2", "A3", "A4", "A5", "A6"]),
        ["1", "2", "3", "x", "x", "x"]
    );
    assert_eq!(
        app.with_workbook(|workbook, _| workbook.undo_depth()),
        depth
    );
    assert_eq!(marked(&mut app), ["A4", "A5", "A6"]);
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
}

#[gpui_kit::test]
fn the_values_of_a_whole_column_are_refused_over_a_hidden_row(cx: &mut TestAppContext) {
    assert_values_of_a_column_are_refused_over_a_hidden_row(cx, |app| app.dispatch(PasteValues));
}

#[gpui_kit::test]
fn the_values_of_a_whole_column_from_the_dialog_are_refused_over_a_hidden_row(
    cx: &mut TestAppContext,
) {
    assert_values_of_a_column_are_refused_over_a_hidden_row(cx, |app| {
        app.dispatch(PasteSpecial);
        app.update_in_window(|workspace, window, cx| {
            workspace.pick_paste_special(Content::Values, window, cx);
        });
        app.dispatch(ApplyPasteSpecial);
    });
}

fn an_agent_write_in_a4<'a>(cx: &'a mut TestAppContext, written: &str) -> Harness<'a> {
    let mut book = Workbook::new_empty().unwrap();
    for cell in ["A1", "A2", "A3"] {
        book.set_input(SHEET, at(cell), "1").unwrap();
    }
    let (mut app, mut calls) = opened(cx, book, 1);
    agent_writes(&mut app, calls.remove(0), "Sheet1", "A4", &[written]);
    assert_eq!(marked(&mut app), ["A4"]);
    app
}

#[gpui_kit::test]
fn the_same_total_from_autosum_settles_the_change(cx: &mut TestAppContext) {
    let mut app = an_agent_write_in_a4(cx, "=SUM(A1:A3)");
    app.select("A1:A3");
    app.dispatch(AutoSum);
    assert_eq!(app.input("A4"), "=SUM(A1:A3)");
    assert!(marked(&mut app).is_empty());
}

#[gpui_kit::test]
fn inserting_the_date_that_the_agent_wrote_settles_the_change(cx: &mut TestAppContext) {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let mut app = an_agent_write_in_a4(cx, &today);
    let written = app.input("A4");
    app.select("A4");
    app.dispatch(InsertDate);
    assert_eq!(app.input("A4"), written);
    assert!(marked(&mut app).is_empty());
}
