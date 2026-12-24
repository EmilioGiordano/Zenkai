use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::recovery;
use crate::session::FileRecord;

fn book_on_disk(directory: &Path) -> (Workbook, PathBuf) {
    let path = directory.join("book.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    source
        .add_worksheet()
        .write_number(0, 0, 1.0)
        .expect("a number fits the cell");
    source.save(&path).expect("the file is written");
    let opened = zenkai_engine::open_xlsx(&path).expect("the file opens");
    (opened.workbook, path)
}

fn open_book<'a>(cx: &'a mut TestAppContext, directory: &Path) -> Harness<'a> {
    let (book, path) = book_on_disk(directory);
    let mut app = Harness::open(cx, book);
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().expect("a workbook is open");
        let document = workspace.documents.get_mut(id).expect("it is loaded");
        document.path = Some(path);
    });
    app
}

fn open_csv<'a>(cx: &'a mut TestAppContext, directory: &Path) -> Harness<'a> {
    let path = directory.join("book.csv");
    std::fs::write(&path, "a,b\n1,2\n").expect("the file is written");
    let mut app = Harness::open(cx, Workbook::new_empty().expect("an empty workbook"));
    app.update_in_window(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.update_in_window(|workspace, window, cx| workspace.confirm_csv_import(window, cx));
    app
}

// An edit that an autosave already wrote a recovery copy for, and a session that lists it.
fn autosaved_edit(app: &mut Harness<'_>, directory: &Path) -> PathBuf {
    app.select("A1");
    app.commit_to_selection("2");
    let recovery_directory = directory.join("recovery");
    std::fs::create_dir_all(&recovery_directory).expect("a recovery folder");
    app.update(|workspace, cx| {
        workspace.recovery_dir = Some(recovery_directory.clone());
        let id = workspace.documents.active_id().expect("a workbook is open");
        let copy = recovery::document_file(&recovery_directory, id);
        std::fs::write(&copy, b"the copy an autosave wrote").expect("the copy is written");
        let document = workspace.documents.get_mut(id).expect("it is loaded");
        assert!(document.dirty);
        document.set_autosaved_at(Some(document.edit_count()));
        workspace.persist_session(cx);
        copy
    })
}

fn recorded_tab(app: &mut Harness<'_>) -> FileRecord {
    app.update(|workspace, _| {
        workspace
            .saved_session
            .clone()
            .expect("the session was recorded")
            .spaces
            .into_iter()
            .flat_map(|space| space.files)
            .find(|file| file.path.is_some())
            .expect("the workbook is listed")
    })
}

fn assert_recorded_with_the_copy(app: &mut Harness<'_>) {
    let before = recorded_tab(app);
    assert!(before.dirty && before.recovery.is_some() && before.file_modified.is_some());
}

fn assert_recorded_clean(app: &mut Harness<'_>) {
    let after = recorded_tab(app);
    assert!(!after.dirty);
    assert_eq!(after.recovery, None);
    assert_eq!(after.file_modified, None);
}

#[gpui_kit::test]
fn saving_records_the_tab_clean_without_the_recovery_copy_or_the_old_file_stamp(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let mut app = open_book(cx, directory.path());
    autosaved_edit(&mut app, directory.path());
    assert_recorded_with_the_copy(&mut app);

    app.dispatch(actions::Save);

    assert_recorded_clean(&mut app);
}

#[gpui_kit::test]
fn saving_removes_the_recovery_copy_the_save_made_obsolete(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let mut app = open_book(cx, directory.path());
    let copy = autosaved_edit(&mut app, directory.path());
    assert!(copy.exists());

    app.dispatch(actions::Save);

    assert!(!copy.exists());
}

#[gpui_kit::test]
fn an_edit_after_a_save_is_not_recorded_with_the_copy_from_before_the_save(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let mut app = open_book(cx, directory.path());
    autosaved_edit(&mut app, directory.path());

    app.dispatch(actions::Save);
    app.commit_to_selection("3");
    app.update(|workspace, cx| workspace.persist_session(cx));

    let after = recorded_tab(&mut app);
    assert!(after.dirty);
    assert_eq!(after.recovery, None);
}

#[gpui_kit::test]
fn an_edit_queued_while_the_save_runs_is_recorded_dirty_without_the_old_copy(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let mut app = open_book(cx, directory.path());
    let copy = autosaved_edit(&mut app, directory.path());

    app.dispatch_unsettled(actions::Save);
    app.commit_to_selection("3");

    let after = recorded_tab(&mut app);
    assert!(after.dirty);
    assert_eq!(after.recovery, None);
    assert!(!copy.exists());
}

#[gpui_kit::test]
fn saving_a_csv_records_the_tab_clean_and_removes_its_recovery_copy(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let mut app = open_csv(cx, directory.path());
    let copy = autosaved_edit(&mut app, directory.path());
    assert_recorded_with_the_copy(&mut app);

    app.dispatch(actions::Save);

    assert_recorded_clean(&mut app);
    assert!(!copy.exists());
}

#[gpui_kit::test]
fn saving_a_changed_first_formula_of_a_filled_column_asks_nothing(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let mut app = open_book(cx, directory.path());
    app.select("H1");
    app.commit_to_selection("=A1+1");
    app.select("H1:H300");
    app.dispatch(actions::FillDown);
    app.dispatch(actions::Save);

    app.select("H1");
    app.commit_to_selection("=A1+2");
    app.dispatch(actions::Save);

    app.update(|workspace, _| {
        let id = workspace.documents.active_id().expect("a workbook is open");
        assert!(!workspace.documents.get_mut(id).expect("it is loaded").dirty);
    });
    let saved = zenkai_engine::open_xlsx(&directory.path().join("book.xlsx"))
        .expect("the file opens")
        .workbook;
    let first = CellPos::parse_a1("H1").expect("a cell");
    assert_eq!(saved.input(SheetId(0), first), "=A1+2");
}
