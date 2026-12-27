use std::path::PathBuf;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_i18n::t;
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use super::move_copy_paths::{block_editing, unblock_editing};
use crate::actions;

const FIRST: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn two_sheets() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(FIRST, at("B2"), "old").unwrap();
    book.add_sheet().unwrap();
    book
}

// The text is in the cell editor, not yet in the cell.
fn typing<'a>(cx: &'a mut TestAppContext, book: Workbook, text: &str) -> Harness<'a> {
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.press("f2");
    app.type_text(text);
    assert_eq!(edited(&mut app).as_deref(), Some(text));
    app
}

fn edited(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, cx| {
        let grid = workspace.grid.read(cx);
        grid.editor().map(|editor| editor.text.clone())
    })
}

fn shown(app: &mut Harness<'_>) -> SheetId {
    app.with_workbook(|_, sheet| sheet)
}

fn first_a1(app: &mut Harness<'_>) -> String {
    app.with_workbook(|book, _| book.input(FIRST, at("A1")))
}

fn sheet_count(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|book, _| book.sheets().len())
}

fn assert_entered(app: &mut Harness<'_>, text: &str) {
    assert_eq!(edited(app), None);
    assert_eq!(first_a1(app), text);
}

// Issue 904: the text was dropped with the editor.
#[gpui_kit::test]
fn a_click_on_another_tab_enters_the_text(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.update_in(|workspace, window, cx| workspace.switch_sheet(SECOND, window, cx));
    app.settle();
    assert_eq!(shown(&mut app), SECOND);
    assert_entered(&mut app, "kept");
    app.undo();
    assert_eq!(first_a1(&mut app), "");
}

#[gpui_kit::test]
fn stepping_to_the_next_sheet_enters_the_text(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.dispatch(actions::NextSheet);
    assert_eq!(shown(&mut app), SECOND);
    assert_entered(&mut app, "kept");
}

#[gpui_kit::test]
fn go_to_another_sheet_enters_the_text_and_selects_there(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.update_in(|workspace, window, cx| workspace.go_to_target("Sheet2!C3", window, cx));
    app.settle();
    assert_eq!(shown(&mut app), SECOND);
    assert_entered(&mut app, "kept");
    let active = app.update(|workspace, cx| workspace.grid.read(cx).selection().active);
    assert_eq!(active, at("C3"));
}

#[gpui_kit::test]
fn a_new_sheet_enters_the_text_and_is_shown(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.dispatch(actions::NewSheet);
    assert_eq!(shown(&mut app), SheetId(2));
    assert_entered(&mut app, "kept");
}

#[gpui_kit::test]
fn a_new_sheet_is_shown_when_another_edit_was_running(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| {
            book.set_input(FIRST, at("C1"), "running")
        });
        workspace.add_sheet(window, cx);
    });
    app.settle();
    assert_eq!(shown(&mut app), SheetId(2));
}

#[gpui_kit::test]
fn a_duplicate_of_the_sheet_holds_the_text(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.dispatch(actions::DuplicateSheet);
    assert_eq!(shown(&mut app), SheetId(1));
    assert_entered(&mut app, "kept");
    assert_eq!(app.input("A1"), "kept");
}

#[gpui_kit::test]
fn hiding_the_sheet_enters_the_text(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.dispatch(actions::HideSheet);
    assert_eq!(shown(&mut app), SECOND);
    assert_entered(&mut app, "kept");
}

// Issue 949: the text went with the editor, so undo brought the sheet back without it.
#[gpui_kit::test]
fn deleting_the_sheet_enters_the_text_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.dispatch(actions::DeleteSheet);
    app.answer_prompt(t!("button.delete"));
    assert_eq!(edited(&mut app), None);
    assert_eq!(sheet_count(&mut app), 1);
    app.undo();
    assert_eq!(sheet_count(&mut app), 2);
    assert_eq!(first_a1(&mut app), "kept");
}

#[gpui_kit::test]
fn deleting_the_sheet_enters_the_text_of_the_formula_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1");
    app.update_in_window(|workspace, window, cx| workspace.open_formula_bar(window, cx));
    app.update_in_window(|workspace, window, cx| {
        let bar = workspace.formula_bar.as_ref().expect("the bar is open");
        bar.input
            .update(cx, |input, cx| input.set_value("kept", window, cx));
    });
    app.dispatch(actions::DeleteSheet);
    app.answer_prompt(t!("button.delete"));
    assert_eq!(sheet_count(&mut app), 1);
    app.undo();
    assert_eq!(first_a1(&mut app), "kept");
}

#[gpui_kit::test]
fn a_refused_deletion_of_the_last_visible_sheet_leaves_the_text_open(cx: &mut TestAppContext) {
    let mut book = two_sheets();
    book.hide_sheet(SECOND).unwrap();
    let mut app = typing(cx, book, "kept");
    app.dispatch(actions::DeleteSheet);
    assert!(!app.update(|workspace, _| workspace.prompts.blocks_input()));
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    assert_eq!(sheet_count(&mut app), 2);
}

#[gpui_kit::test]
fn a_sheet_deletion_that_is_cancelled_keeps_the_text(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    app.dispatch(actions::DeleteSheet);
    app.answer_prompt(t!("button.cancel"));
    assert_eq!(sheet_count(&mut app), 2);
    assert_entered(&mut app, "kept");
}

#[gpui_kit::test]
fn a_sheet_is_not_deleted_while_its_text_cannot_be_entered(cx: &mut TestAppContext) {
    let mut app = typing(cx, two_sheets(), "kept");
    block_editing(&mut app);
    app.dispatch(actions::DeleteSheet);
    assert!(!app.update(|workspace, _| workspace.prompts.blocks_input()));
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    assert!(
        app.notice_texts()
            .contains(&t!("notice.still_calculating").to_string())
    );
    unblock_editing(&mut app);
    assert_eq!(sheet_count(&mut app), 2);
}

#[gpui_kit::test]
fn unhiding_a_sheet_enters_the_text(cx: &mut TestAppContext) {
    let mut book = two_sheets();
    book.hide_sheet(SECOND).unwrap();
    let mut app = typing(cx, book, "kept");
    app.dispatch(actions::UnhideSheet);
    app.dispatch(actions::ConfirmUnhide);
    assert_eq!(shown(&mut app), SECOND);
    assert_entered(&mut app, "kept");
}

fn typing_in_a_file(cx: &mut TestAppContext) -> (Harness<'_>, tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("typed.xlsx");
    let snapshot = two_sheets()
        .save_snapshot(&path, SaveTarget::Document)
        .unwrap();
    save_xlsx(snapshot).unwrap();
    let mut app = typing(cx, open_xlsx(&path).unwrap().workbook, "kept");
    let file = path.clone();
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().path = Some(file);
    });
    (app, directory, path)
}

#[gpui_kit::test]
fn a_save_writes_the_text_still_being_typed(cx: &mut TestAppContext) {
    let (mut app, _directory, path) = typing_in_a_file(cx);
    app.dispatch(actions::Save);
    app.advance(std::time::Duration::from_secs(1));
    assert_entered(&mut app, "kept");
    let stored = open_xlsx(&path).unwrap().workbook;
    assert_eq!(stored.input(FIRST, at("A1")), "kept");
    assert!(!app.update(|workspace, _| workspace.documents.active().unwrap().dirty));
}

#[gpui_kit::test]
fn an_edit_opened_and_not_changed_marks_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("B2");
    app.press("f2");
    app.dispatch(actions::NextSheet);
    assert_eq!(shown(&mut app), SECOND);
    assert_eq!(edited(&mut app), None);
    assert!(!app.update(|workspace, _| workspace.documents.active().unwrap().dirty));
}

// A running conversion blocks every edit, so the text cannot be entered yet.
#[gpui_kit::test]
fn a_text_that_cannot_be_entered_yet_stays_in_its_cell(cx: &mut TestAppContext) {
    let (mut app, _directory, path) = typing_in_a_file(cx);
    block_editing(&mut app);
    app.dispatch(actions::NextSheet);
    app.dispatch(actions::NewSheet);
    app.update_in(|workspace, window, cx| workspace.go_to_target("Sheet2!C3", window, cx));
    app.dispatch(actions::Save);
    app.advance(std::time::Duration::from_secs(1));
    assert_eq!(shown(&mut app), FIRST);
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    assert_eq!(
        app.with_workbook(|book, _| book.sheets().len()),
        2,
        "no sheet was added"
    );
    let stored = open_xlsx(&path).unwrap().workbook;
    assert_eq!(stored.input(FIRST, at("A1")), "");
    let refused = zenkai_i18n::t!("notice.still_calculating").to_string();
    assert!(app.notice_texts().contains(&refused));

    unblock_editing(&mut app);
    app.dispatch(actions::NextSheet);
    assert_eq!(shown(&mut app), SECOND);
    assert_entered(&mut app, "kept");
}

// The same characters make a number of a number stored as text, so they are an edit.
#[gpui_kit::test]
fn the_same_text_typed_over_a_cell_is_entered(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("stored-as-text.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "123").unwrap();
    source.add_worksheet();
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(FIRST, at("C1"), "=SUM(A1)").unwrap();
    assert_eq!(book.cell(FIRST, at("C1")).text, "0");

    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.type_text("123");
    app.dispatch(actions::NextSheet);
    assert_eq!(shown(&mut app), SECOND);
    let sum = app.with_workbook(|book, _| book.cell(FIRST, at("C1")).text);
    assert_eq!(sum, "123");
}

fn sheets(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|book, _| book.sheets().len())
}

// A sheet was just added, and a text is being typed on the first one.
fn typing_after_a_new_sheet(cx: &mut TestAppContext) -> Harness<'_> {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch(actions::NewSheet);
    app.update_in(|workspace, window, cx| workspace.switch_sheet(FIRST, window, cx));
    app.settle();
    app.select("A1");
    app.type_text("kept");
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    app
}

// Issue 930: the step took the new sheet back and the text went with the editor.
#[gpui_kit::test]
fn an_undo_while_typing_keeps_the_text(cx: &mut TestAppContext) {
    let mut app = typing_after_a_new_sheet(cx);
    app.undo();
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    assert_eq!(sheets(&mut app), 3);
    app.press("enter");
    assert_entered(&mut app, "kept");
    app.undo();
    app.undo();
    assert_eq!(first_a1(&mut app), "");
    assert_eq!(sheets(&mut app), 2);
}

#[gpui_kit::test]
fn a_redo_while_typing_keeps_the_text(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch(actions::NewSheet);
    app.undo();
    assert_eq!(sheets(&mut app), 2);
    app.update_in(|workspace, window, cx| workspace.switch_sheet(FIRST, window, cx));
    app.settle();
    app.select("A1");
    app.type_text("kept");
    app.dispatch(actions::Redo);
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    assert_eq!(sheets(&mut app), 2);
    app.press("escape");
    app.dispatch(actions::Redo);
    assert_eq!(sheets(&mut app), 3);
}

// The button of the toolbar does not take the focus from the bar, so nothing entered its text.
#[gpui_kit::test]
fn an_undo_while_typing_in_the_formula_bar_keeps_the_text(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch(actions::NewSheet);
    app.select("A1");
    app.update_in(|workspace, window, cx| {
        workspace.open_formula_bar(window, cx);
        let bar = workspace.formula_bar.as_ref().unwrap();
        bar.input
            .update(cx, |input, cx| input.set_value("kept", window, cx));
    });
    app.undo();
    assert_eq!(sheets(&mut app), 3);
    app.update_in(|workspace, window, cx| workspace.close_formula_bar(true, window, cx));
    app.settle();
    assert_eq!(app.input("A1"), "kept");
}

// Issue 947: the end of a change of the sheets dropped what was typed while it ran.
#[gpui_kit::test]
fn text_typed_while_a_sheet_is_added_stays(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1");
    app.dispatch_unsettled(actions::NewSheet);
    app.type_text_unsettled("kept");
    assert_eq!(sheets(&mut app), 2);
    app.settle();
    assert_eq!(sheets(&mut app), 3);
    assert_eq!(shown(&mut app), FIRST);
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    app.press("enter");
    assert_entered(&mut app, "kept");
}

#[gpui_kit::test]
fn text_typed_while_a_new_sheet_is_undone_stays(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.dispatch(actions::NewSheet);
    app.update_in(|workspace, window, cx| workspace.switch_sheet(FIRST, window, cx));
    app.settle();
    app.select("A1");
    app.dispatch_unsettled(actions::Undo);
    app.type_text_unsettled("kept");
    assert_eq!(sheets(&mut app), 3);
    app.settle();
    assert_eq!(sheets(&mut app), 2);
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    app.press("enter");
    assert_entered(&mut app, "kept");
}

#[gpui_kit::test]
fn text_typed_while_its_sheet_moves_goes_with_the_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1");
    app.dispatch_unsettled(actions::MoveSheetRight);
    app.type_text_unsettled("kept");
    app.settle();
    assert_eq!(
        app.with_workbook(|book, _| book.input(SECOND, at("B2"))),
        "old"
    );
    assert_eq!(shown(&mut app), SECOND);
    assert_eq!(edited(&mut app).as_deref(), Some("kept"));
    app.press("enter");
    assert_eq!(
        app.with_workbook(|book, _| book.input(SECOND, at("A1"))),
        "kept"
    );
    assert_eq!(first_a1(&mut app), "");
}

#[gpui_kit::test]
fn formula_bar_text_typed_while_its_sheet_moves_goes_with_the_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1");
    app.dispatch_unsettled(actions::MoveSheetRight);
    app.update_in(|workspace, window, cx| {
        workspace.open_formula_bar(window, cx);
        let bar = workspace.formula_bar.as_ref().expect("the bar opens");
        let input = bar.input.clone();
        input.update(cx, |input, cx| input.set_value("kept", window, cx));
    });
    app.settle();
    app.update_in(|workspace, window, cx| workspace.close_formula_bar(true, window, cx));
    app.settle();
    assert_eq!(
        app.with_workbook(|book, _| book.input(SECOND, at("A1"))),
        "kept"
    );
    assert_eq!(first_a1(&mut app), "");
}

// Its cell is gone: the text is in no other sheet, and a notice says so.
#[gpui_kit::test]
fn text_typed_while_its_sheet_is_deleted_is_named_in_a_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.update_in(|workspace, window, cx| workspace.switch_sheet(SECOND, window, cx));
    app.settle();
    app.select("A1");
    // What the command does once its question is answered.
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.delete_sheet(SECOND));
    });
    app.type_text_unsettled("lost");
    assert_eq!(edited(&mut app).as_deref(), Some("lost"));
    app.settle();
    assert_eq!(sheets(&mut app), 1);
    assert_eq!(edited(&mut app), None);
    assert_eq!(first_a1(&mut app), "");
    assert!(app.notice_texts().contains(&gone_notice()));
}

fn gone_notice() -> String {
    zenkai_i18n::t!("notice.typed_sheet_gone").to_string()
}

#[gpui_kit::test]
fn text_typed_while_its_sheet_is_hidden_is_named_in_a_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1");
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.hide_sheet(FIRST));
    });
    app.type_text_unsettled("lost");
    app.settle();
    assert_eq!(shown(&mut app), SECOND);
    assert_eq!(edited(&mut app), None);
    assert!(app.notice_texts().contains(&gone_notice()));
}

// The bar kept the place of its sheet, where another sheet is now.
fn bar_text_on_a_deleted_sheet<'a>(cx: &'a mut TestAppContext, typed: &str) -> Harness<'a> {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1");
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.delete_sheet(FIRST));
        workspace.open_formula_bar(window, cx);
        let bar = workspace.formula_bar.as_ref().expect("the bar opens");
        let input = bar.input.clone();
        input.update(cx, |input, cx| {
            input.set_value(typed.to_string(), window, cx)
        });
    });
    app.settle();
    assert_eq!(sheets(&mut app), 1);
    assert!(app.update(|workspace, _| workspace.formula_bar.is_none()));
    assert_eq!(first_a1(&mut app), "");
    app
}

#[gpui_kit::test]
fn formula_bar_text_of_a_deleted_sheet_goes_to_no_other(cx: &mut TestAppContext) {
    let mut app = bar_text_on_a_deleted_sheet(cx, "lost");
    assert!(app.notice_texts().contains(&gone_notice()));
}

#[gpui_kit::test]
fn a_formula_bar_with_nothing_typed_closes_without_a_notice(cx: &mut TestAppContext) {
    let mut app = bar_text_on_a_deleted_sheet(cx, "");
    assert!(!app.notice_texts().contains(&gone_notice()));
}
