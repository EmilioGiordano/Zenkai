// Spec: a CSV holds one sheet, so a workbook that has more stays unsaved after a save over it.
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook, open_xlsx};
use zenkai_i18n::t;
use zenkai_types::CellPos;

use super::harness::Harness;
use super::lifecycle::Lifecycle;
use crate::actions;
use crate::close_prompt::CloseGoal;
use crate::recovery;

pub(super) const CSV: &str = "a,b\n1,2\n";

pub(super) fn open_text<'a>(cx: &'a mut TestAppContext, path: &Path, text: &str) -> Harness<'a> {
    std::fs::write(path, text).unwrap();
    let path = path.to_path_buf();
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in_window(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.update_in_window(|workspace, window, cx| workspace.confirm_csv_import(window, cx));
    assert_eq!(app.input("A1"), "a");
    app
}

// Leaves the sheet of the file on screen.
pub(super) fn type_in_a_new_sheet(app: &mut Harness<'_>, text: &str) {
    app.dispatch(actions::NewSheet);
    assert_eq!(app.input("A1"), "");
    app.select("A1");
    app.commit_to_selection(text);
    app.dispatch(actions::PreviousSheet);
    assert_eq!(app.input("A1"), "a");
}

pub(super) fn save_keeping_the_csv(app: &mut Harness<'_>) {
    app.dispatch(actions::Save);
    app.answer_prompt(t!("button.keep_csv"));
}

fn asks_to_close(app: &mut Harness<'_>) -> bool {
    app.dispatch(actions::CloseDocument);
    app.update(|workspace, _| workspace.close_dialog.is_some())
}

pub(super) fn no_workbook_is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().is_none())
}

pub(super) fn autosave(app: &mut Harness<'_>, directory: &Path) -> PathBuf {
    let recovery_directory = directory.join("recovery");
    std::fs::create_dir_all(&recovery_directory).unwrap();
    let copy = app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        let copy = recovery::document_file(&recovery_directory, id);
        workspace.recovery_dir = Some(recovery_directory);
        let document = workspace.documents.get_mut(id).unwrap();
        document.pause_editing_in_test();
        workspace.autosave(id, Duration::ZERO, window, cx);
        copy
    });
    app.settle();
    copy
}

fn first_cells(path: &Path) -> Vec<String> {
    let book = open_xlsx(path).unwrap().workbook;
    let sheets = book.sheets();
    let first = |sheet: &zenkai_types::SheetInfo| book.cell(sheet.id, CellPos::default()).text;
    sheets.iter().map(first).collect()
}

fn write_an_xlsx(path: &Path, text: &str) {
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet().write_string(0, 0, text).unwrap();
    source.save(path).unwrap();
}

fn open_and_edit_an_xlsx(app: &mut Harness<'_>, directory: &Path) -> PathBuf {
    let path = directory.join("other.xlsx");
    write_an_xlsx(&path, "old");
    let opened = path.clone();
    app.update_in_window(|workspace, window, cx| workspace.open_path(opened, window, cx));
    app.settle();
    assert_eq!(app.input("A1"), "old");
    app.select("A1");
    app.commit_to_selection("edited");
    path
}

fn quit_saving_all(app: &mut Harness<'_>) {
    app.update_in_window(|workspace, window, cx| {
        workspace.request_close(CloseGoal::Quit, window, cx)
    });
    app.dispatch(actions::ConfirmCloseDialog);
}

// Issue 1187: the workbook closed without a question and the other sheet was lost.
#[gpui_kit::test]
fn closing_a_csv_saved_with_another_sheet_asks(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");

    save_keeping_the_csv(&mut app);

    assert!(asks_to_close(&mut app));
}

#[gpui_kit::test]
fn closing_a_tsv_saved_with_another_sheet_asks(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.tsv"), "a\tb\n1\t2\n");
    type_in_a_new_sheet(&mut app, "kept");

    save_keeping_the_csv(&mut app);

    assert!(asks_to_close(&mut app));
}

// The name and the place of a sheet are in no CSV either.
#[gpui_kit::test]
fn an_empty_second_sheet_counts_as_one(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    app.dispatch(actions::NewSheet);
    app.dispatch(actions::PreviousSheet);

    save_keeping_the_csv(&mut app);

    assert!(asks_to_close(&mut app));
}

#[gpui_kit::test]
fn a_saved_csv_of_one_sheet_closes_without_a_question(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    app.select("A1");
    app.commit_to_selection("edited");

    app.dispatch(actions::Save);

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited,b\n1,2\n");
    assert!(!asks_to_close(&mut app));
    assert!(no_workbook_is_open(&mut app));
}

#[gpui_kit::test]
fn each_save_says_that_only_one_sheet_was_written_and_asks_once(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    type_in_a_new_sheet(&mut app, "kept");

    save_keeping_the_csv(&mut app);
    app.dispatch(actions::Save);

    let told = t!("notice.saved_active_sheet_only", path = path.display());
    let notices = app.notice_texts();
    assert_eq!(notices.iter().filter(|text| **text == told).count(), 2);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CSV);
    assert!(asks_to_close(&mut app));
}

#[gpui_kit::test]
fn the_recovery_copy_stays_and_the_next_autosave_renews_it(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");
    let copy = autosave(&mut app, directory.path());
    assert_eq!(first_cells(&copy), ["a", "kept"]);
    app.select("A1");
    app.commit_to_selection("edited");

    save_keeping_the_csv(&mut app);

    assert_eq!(first_cells(&copy), ["a", "kept"]);
    autosave(&mut app, directory.path());
    assert_eq!(first_cells(&copy), ["edited", "kept"]);
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        assert!(document.needs_recovery() && document.recovery_is_current());
        assert!(!document.can_unload());
    });
}

// The earlier answer was about a save that left the other sheet in the workbook.
#[gpui_kit::test]
fn save_in_the_closing_question_asks_again_and_closes_the_tab(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");
    let copy = autosave(&mut app, directory.path());
    save_keeping_the_csv(&mut app);
    assert!(asks_to_close(&mut app));

    app.dispatch(actions::ConfirmCloseDialog);
    app.answer_prompt(t!("button.keep_csv"));

    assert!(no_workbook_is_open(&mut app));
    assert!(!copy.exists());
}

#[gpui_kit::test]
fn cancelling_what_a_csv_cannot_hold_keeps_the_tab_unsaved(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");
    let copy = autosave(&mut app, directory.path());
    save_keeping_the_csv(&mut app);
    assert!(asks_to_close(&mut app));

    app.dispatch(actions::ConfirmCloseDialog);
    app.answer_prompt(t!("button.cancel"));

    assert_eq!(first_cells(&copy), ["a", "kept"]);
    assert!(asks_to_close(&mut app));
}

#[gpui_kit::test]
fn quitting_saves_each_workbook_and_ends(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");
    let copy = autosave(&mut app, directory.path());
    save_keeping_the_csv(&mut app);
    let other = open_and_edit_an_xlsx(&mut app, directory.path());

    quit_saving_all(&mut app);
    app.answer_prompt(t!("button.keep_csv"));

    assert_eq!(first_cells(&other), ["edited"]);
    assert!(app.update(|workspace, _| workspace.lifecycle == Lifecycle::Closing));
    assert!(
        !copy.exists(),
        "the sheet comes back although it was given up"
    );
}

#[gpui_kit::test]
fn a_quit_called_off_at_another_workbook_leaves_the_csv_unsaved(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");
    let copy = autosave(&mut app, directory.path());
    let other = open_and_edit_an_xlsx(&mut app, directory.path());
    write_an_xlsx(&other, "changed by another program");

    quit_saving_all(&mut app);
    app.answer_prompt(t!("button.keep_csv"));
    app.answer_prompt(t!("button.cancel"));

    assert!(app.update(|workspace, _| workspace.lifecycle == Lifecycle::Running));
    assert_eq!(first_cells(&copy), ["a", "kept"]);
    let unsaved = app.update(|workspace, _| workspace.documents.unsaved());
    let names: Vec<&str> = unsaved.iter().map(|book| book.name.as_str()).collect();
    assert_eq!(names, ["book.csv", "other.xlsx"]);
}
