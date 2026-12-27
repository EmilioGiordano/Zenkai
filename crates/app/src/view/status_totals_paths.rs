use std::path::Path;
use std::time::Duration;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, SheetId, ShownValues};

use super::harness::Harness;
use crate::actions;
use crate::document::SharedWorkbook;
use crate::filter::list_state::Outcome;
use crate::recovery;
use crate::stats::OUTDATED_SHOWN;

const SHEET: SheetId = SheetId(0);
const COLUMN_A: &str = "A1:A1048576";
const COLUMN_B: &str = "B1:B1048576";
const WHOLE_SHEET: &str = "A1:XFD1048576";

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A handful of filled cells down to the last row: the sheet is as tall as any, not as full.
fn tall() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "1"),
        ("B1", "10"),
        ("A2", "text"),
        ("A600000", "2"),
        ("B600000", "=1/0"),
        ("A1048576", "4"),
        ("B1048576", "20"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn totals(app: &mut Harness<'_>) -> Option<(u64, f64)> {
    app.update(|workspace, _| workspace.stats.map(|stats| (stats.count, stats.sum)))
}

#[gpui_kit::test]
fn a_whole_column_over_a_million_rows_has_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[COLUMN_A]);
    assert_eq!(totals(&mut app), Some((4, 7.0)));
}

#[gpui_kit::test]
fn several_whole_columns_over_a_million_rows_have_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[COLUMN_A, COLUMN_B, "A1:XFD1"]);
    assert_eq!(totals(&mut app), Some((9, 48.0)));
}

#[gpui_kit::test]
fn the_whole_sheet_over_a_million_rows_has_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[WHOLE_SHEET]);
    assert_eq!(totals(&mut app), Some((7, 37.0)));
}

// The totals are asked for and not made yet: nothing runs until the test settles.
fn select_unsettled(app: &mut Harness<'_>, area: &str) {
    let area = Range::parse_a1(area).unwrap();
    app.update(|workspace, cx| {
        let grid = workspace.grid.clone();
        grid.update(cx, |grid, cx| grid.select(area.start, area.end, cx));
    });
}

#[gpui_kit::test]
fn a_selection_made_before_the_totals_end_gets_its_own(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    select_unsettled(&mut app, WHOLE_SHEET);
    select_unsettled(&mut app, COLUMN_A);
    select_unsettled(&mut app, COLUMN_B);
    app.settle();
    assert_eq!(totals(&mut app), Some((3, 30.0)));
    select_unsettled(&mut app, WHOLE_SHEET);
    select_unsettled(&mut app, "A1:A2");
    app.settle();
    assert_eq!(totals(&mut app), Some((2, 1.0)));
}

#[gpui_kit::test]
fn an_edit_made_before_the_totals_end_is_in_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    select_unsettled(&mut app, COLUMN_A);
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.set_input(SHEET, at("A5"), "100"));
    });
    app.settle();
    assert_eq!(totals(&mut app), Some((5, 107.0)));
}

#[gpui_kit::test]
fn another_sheet_shown_before_the_totals_end_gets_its_own(cx: &mut TestAppContext) {
    let mut book = tall();
    let other = book.add_sheet().unwrap();
    book.set_input(other, at("A1"), "5").unwrap();
    book.set_input(other, at("A2"), "6").unwrap();
    let mut app = Harness::open(cx, book);
    select_unsettled(&mut app, WHOLE_SHEET);
    app.update_in(|workspace, window, cx| workspace.switch_sheet(other, window, cx));
    select_unsettled(&mut app, COLUMN_A);
    app.settle();
    assert_eq!(totals(&mut app), Some((2, 11.0)));
}

#[gpui_kit::test]
fn the_totals_before_stay_a_moment_and_then_leave_the_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&["A1:B1"]);
    // No totals are made while an edit waits, so those of the next selection do not come.
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().unwrap();
        document.queue_in_test(Box::new(|_| Ok(())));
    });
    app.select_areas(&[COLUMN_A]);
    assert_eq!(totals(&mut app), Some((2, 11.0)));
    app.advance(OUTDATED_SHOWN);
    assert_eq!(totals(&mut app), None);
}

#[gpui_kit::test]
fn new_totals_outlive_the_moment_the_ones_before_were_shown(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&["A1:B1"]);
    app.select_areas(&[COLUMN_A]);
    app.advance(OUTDATED_SHOWN);
    assert_eq!(totals(&mut app), Some((4, 7.0)));
}

#[gpui_kit::test]
fn an_undo_made_before_the_totals_end_is_in_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select("A5");
    app.commit_to_selection("100");
    select_unsettled(&mut app, COLUMN_A);
    app.dispatch_unsettled(actions::Undo);
    app.settle();
    assert_eq!(app.input("A5"), "");
    assert_eq!(totals(&mut app), Some((4, 7.0)));
}

#[gpui_kit::test]
fn a_filter_cleared_before_the_totals_end_gives_back_its_rows(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    let rows = [
        ["Group", "Amount"],
        ["keep", "10"],
        ["drop", "100"],
        ["keep", "20"],
    ]
    .map(|row| row.map(str::to_string).to_vec());
    book.set_inputs(SHEET, at("A1"), &rows).unwrap();
    book.toggle_auto_filter(SHEET, Range::parse_a1("A1:B4").unwrap())
        .unwrap();
    let shown = ShownValues {
        values: vec!["keep".to_string()],
        blanks: false,
    };
    let group = ColIdx::clamped(0);
    book.set_column_filter(SHEET, group, Some(shown)).unwrap();
    let mut app = Harness::open(cx, book);
    app.select_areas(&[COLUMN_B]);
    assert_eq!(totals(&mut app), Some((3, 30.0)));

    app.update(|workspace, cx| workspace.refresh_stats(cx));
    app.update_in(|workspace, window, cx| {
        workspace.apply_filter(SHEET, group, Outcome::Clear, window, cx)
    });
    app.settle();
    assert_eq!(totals(&mut app), Some((4, 130.0)));
}

#[gpui_kit::test]
fn a_sheet_deleted_before_its_totals_end_leaves_none_of_them(cx: &mut TestAppContext) {
    let mut book = tall();
    let other = book.add_sheet().unwrap();
    book.set_input(other, at("A1"), "5").unwrap();
    book.set_input(other, at("A2"), "6").unwrap();
    let mut app = Harness::open(cx, book);
    select_unsettled(&mut app, WHOLE_SHEET);
    // What the menu command runs once its question is answered.
    app.update_in(|workspace, window, cx| {
        let asked = workspace.documents.active_id().unwrap();
        workspace.delete_confirmed_sheet(asked, "Sheet1".to_string(), window, cx);
    });
    app.settle();
    assert_eq!(app.input("A2"), "6");
    app.select_areas(&[COLUMN_A]);
    app.advance(OUTDATED_SHOWN);
    assert_eq!(totals(&mut app), Some((2, 11.0)));
}

#[gpui_kit::test]
fn the_release_notes_shown_before_the_totals_end_cancel_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    select_unsettled(&mut app, COLUMN_A);
    app.update_in(|workspace, window, cx| workspace.show_whats_new(window, cx));
    app.settle();
    assert_eq!(totals(&mut app), None);
}

fn shared(app: &mut Harness<'_>) -> SharedWorkbook {
    app.update(|workspace, _| workspace.documents.active().unwrap().shared_workbook())
}

// Column A with 1, column C with what an earlier copy left on the clipboard.
fn with_an_earlier_copy(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("A1", "1"), ("A2", "2"), ("C1", "old")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("C1");
    app.dispatch(actions::Copy);
    app
}

// The command and a paste in E1 right after it, while a thread of the totals reads.
fn paste_at_once_after(app: &mut Harness<'_>, command: impl gpui_kit::Action) {
    select_unsettled(app, COLUMN_A);
    let workbook = shared(app);
    let reading = workbook.read().unwrap();
    app.dispatch_unsettled(command);
    select_unsettled(app, "E1");
    app.dispatch_unsettled(actions::Paste);
    drop(reading);
    app.settle();
}

#[gpui_kit::test]
fn a_column_copied_while_its_totals_are_made_is_pasted_at_once(cx: &mut TestAppContext) {
    let mut app = with_an_earlier_copy(cx);
    paste_at_once_after(&mut app, actions::Copy);
    assert_eq!(
        ["A1", "A2", "E1", "E2"].map(|cell| app.input(cell)),
        ["1", "2", "1", "2"]
    );
}

#[gpui_kit::test]
fn a_column_cut_while_its_totals_are_made_is_moved_at_once(cx: &mut TestAppContext) {
    let mut app = with_an_earlier_copy(cx);
    paste_at_once_after(&mut app, actions::Cut);
    assert_eq!(
        ["A1", "A2", "E1", "E2"].map(|cell| app.input(cell)),
        ["", "", "1", "2"]
    );
}

// Never read from a file, so a save writes every part. One that copies the parts of the file
// it was read from keeps the active tab found there, whatever sheet is selected.
fn two_sheets_not_on_disk<'a>(cx: &'a mut TestAppContext, path: &Path) -> Harness<'a> {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "1").unwrap();
    book.add_sheet().unwrap();
    book.select_sheet(SHEET);
    let mut app = Harness::open(cx, book);
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().path = Some(path.to_path_buf());
    });
    app
}

fn selected(app: &mut Harness<'_>) -> SheetId {
    app.with_workbook(|workbook, _| workbook.selected_sheet())
}

fn selected_in(path: &Path) -> SheetId {
    let opened = zenkai_engine::open_xlsx(path).unwrap();
    opened.workbook.selected_sheet()
}

#[gpui_kit::test]
fn a_save_while_the_totals_are_made_keeps_the_sheet_on_screen(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.xlsx");
    let mut app = two_sheets_not_on_disk(cx, &path);
    app.select("A1");
    app.commit_to_selection("5");
    select_unsettled(&mut app, COLUMN_A);
    let workbook = shared(&mut app);
    let reading = workbook.read().unwrap();
    app.dispatch_unsettled(actions::NextSheet);
    app.dispatch_unsettled(actions::Save);
    assert_eq!(selected(&mut app), SHEET, "the window could not select it");
    drop(reading);
    app.settle();
    assert_eq!(selected(&mut app), SheetId(1));
    assert_eq!(selected_in(&path), SheetId(1));
}

#[gpui_kit::test]
fn an_autosave_while_the_totals_are_made_keeps_the_sheet_on_screen(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.xlsx");
    let mut app = two_sheets_not_on_disk(cx, &path);
    let recovery_directory = directory.path().join("recovery");
    std::fs::create_dir_all(&recovery_directory).unwrap();
    let copy = app.update(|workspace, _| {
        workspace.recovery_dir = Some(recovery_directory.clone());
        let document = workspace.documents.active_mut().unwrap();
        // Unsaved with no edit of this run, as when restored: an autosave does not wait for a
        // pause in the edits.
        document.dirty = true;
        recovery::document_file(&recovery_directory, document.id)
    });
    select_unsettled(&mut app, COLUMN_A);
    let workbook = shared(&mut app);
    let reading = workbook.read().unwrap();
    app.dispatch_unsettled(actions::NextSheet);
    app.update_in(|workspace, window, cx| workspace.autosave_all(Duration::ZERO, window, cx));
    assert_eq!(selected(&mut app), SHEET, "the window could not select it");
    drop(reading);
    app.settle();
    assert_eq!(selected(&mut app), SheetId(1));
    assert_eq!(selected_in(&copy), SheetId(1));
    assert!(!path.exists(), "the file itself is not written");
}
