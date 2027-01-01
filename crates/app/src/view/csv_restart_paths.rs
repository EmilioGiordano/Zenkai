// Spec: after a crash, a CSV that has other sheets comes back from its recovery copy, and a copy
// older than the file never replaces the file without a question.
use std::path::Path;
use std::time::Duration;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;

use super::csv_sheets_paths::{
    CSV, autosave, no_workbook_is_open, open_text, save_keeping_the_csv, type_in_a_new_sheet,
};
use super::harness::Harness;
use crate::actions;
use crate::session::{Loaded, Session};

// The name that another process gave its copy; the next start never uses the same one.
const COPY: &str = "autosave-1-1-7.xlsx";

// What a crash now leaves for the next start, with the last session written on its own clock.
fn session_after_a_crash(app: &mut Harness<'_>, directory: &Path) -> Session {
    let session = app.update(|workspace, cx| {
        workspace.persist_session(cx);
        workspace.saved_session.clone().unwrap()
    });
    let mut session: Session =
        serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
    let record = session
        .spaces
        .iter_mut()
        .flat_map(|space| &mut space.files)
        .find(|file| file.path.is_some())
        .unwrap();
    let written = record.recovery.replace(COPY.to_string()).unwrap();
    let recovery = directory.join("recovery");
    std::fs::rename(recovery.join(written), recovery.join(COPY)).unwrap();
    session
}

fn start_again<'a>(
    cx: &'a mut TestAppContext,
    directory: &Path,
    session: Session,
    a1: &str,
) -> Harness<'a> {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let recovery = directory.join("recovery");
    app.update_in_window(|workspace, window, cx| {
        workspace.recovery_dir = Some(recovery);
        workspace.apply_session(
            Loaded::Restored(session),
            true,
            Vec::new(),
            None,
            window,
            cx,
        );
    });
    app.settle();
    assert_eq!(app.input("A1"), a1);
    assert_eq!(app.with_workbook(|book, _| book.sheets().len()), 2);
    app
}

// Only the question about a file that changed has that answer.
fn assert_save_asks_before_it_replaces(app: &mut Harness<'_>, path: &Path, text: &str) {
    app.dispatch(actions::Save);
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    app.answer_prompt(t!("button.replace"));
}

fn a_copy_older_than_the_save_asks(cx: &mut TestAppContext, name: &str, opened: &str, saved: &str) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(name);
    let mut app = open_text(cx, &path, opened);
    type_in_a_new_sheet(&mut app, "kept");
    autosave(&mut app, directory.path());
    app.select("A1");
    app.commit_to_selection("saved");
    save_keeping_the_csv(&mut app);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    let session = session_after_a_crash(&mut app, directory.path());

    let mut app = start_again(cx, directory.path(), session, "a");

    assert_save_asks_before_it_replaces(&mut app, &path, saved);
}

#[gpui_kit::test]
fn a_csv_back_from_a_copy_older_than_its_save_asks_before_it_replaces(cx: &mut TestAppContext) {
    a_copy_older_than_the_save_asks(cx, "book.csv", CSV, "saved,b\n1,2\n");
}

#[gpui_kit::test]
fn a_tsv_back_from_a_copy_older_than_its_save_asks_before_it_replaces(cx: &mut TestAppContext) {
    a_copy_older_than_the_save_asks(cx, "book.tsv", "a\tb\n1\t2\n", "saved\tb\n1\t2\n");
}

#[gpui_kit::test]
fn a_crash_after_an_edit_made_during_the_save_asks_too(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    type_in_a_new_sheet(&mut app, "kept");
    save_keeping_the_csv(&mut app);
    autosave(&mut app, directory.path());
    app.select("A1");
    app.commit_to_selection("saved");

    app.dispatch_unsettled(actions::Save);
    app.commit_to_selection("typed during the save");

    let saved = std::fs::read_to_string(&path).unwrap();
    assert_ne!(saved, CSV);
    let session = session_after_a_crash(&mut app, directory.path());
    let mut app = start_again(cx, directory.path(), session, "a");
    assert_save_asks_before_it_replaces(&mut app, &path, &saved);
}

#[gpui_kit::test]
fn a_copy_renewed_after_the_save_does_not_take_the_file_for_changed(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    type_in_a_new_sheet(&mut app, "kept");
    autosave(&mut app, directory.path());
    app.select("A1");
    app.commit_to_selection("saved");
    save_keeping_the_csv(&mut app);
    autosave(&mut app, directory.path());
    let session = session_after_a_crash(&mut app, directory.path());

    let mut app = start_again(cx, directory.path(), session, "saved");

    app.dispatch(actions::Save);
    app.answer_prompt(t!("button.keep_csv"));
}

#[gpui_kit::test]
fn a_copy_that_holds_what_was_saved_does_not_take_the_file_for_changed(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    type_in_a_new_sheet(&mut app, "kept");
    autosave(&mut app, directory.path());
    save_keeping_the_csv(&mut app);
    let session = session_after_a_crash(&mut app, directory.path());

    let mut app = start_again(cx, directory.path(), session, "a");

    app.dispatch(actions::Save);
    app.answer_prompt(t!("button.keep_csv"));
}

#[gpui_kit::test]
fn closing_without_saving_while_a_copy_is_written_leaves_none(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");
    let copy = autosave(&mut app, directory.path());
    app.select("A1");
    app.commit_to_selection("edited");

    app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        let document = workspace.documents.get_mut(id).unwrap();
        document.pause_editing_in_test();
        workspace.autosave(id, Duration::ZERO, window, cx);
        workspace.close_document(id, window, cx);
        workspace.discard_close_dialog(window, cx);
    });
    app.settle();

    assert!(no_workbook_is_open(&mut app));
    assert!(!copy.exists());
}
