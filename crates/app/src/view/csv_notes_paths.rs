// Spec: a save over a CSV asks once before it loses what the file cannot hold, notes included.
use gpui_kit::TestAppContext;
use zenkai_i18n::t;

use super::csv_sheets_paths::{CSV, open_text, save_keeping_the_csv};
use super::harness::Harness;
use super::note_test_helpers::{is_dirty, note_text_at};
use crate::actions;

fn write_a_note(app: &mut Harness<'_>, a1: &str, text: &str) {
    app.select(a1);
    app.press("shift-f2");
    app.type_text(text);
    app.press("escape");
    assert_eq!(note_text_at(app, a1).as_deref(), Some(text));
}

// Issue 1189: the file was written and the note was gone without a word.
#[gpui_kit::test]
fn a_save_with_only_a_note_added_asks(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    write_a_note(&mut app, "A1", "Check this");

    app.dispatch(actions::Save);

    let question = t!("save.csv_loses_detail", list = t!("save.csv_loss.notes"));
    assert_eq!(app.prompt_detail(), Some(question));
    assert!(is_dirty(&mut app));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CSV);
}

#[gpui_kit::test]
fn notes_are_asked_about_once(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    write_a_note(&mut app, "A1", "Check this");
    save_keeping_the_csv(&mut app);
    assert!(!is_dirty(&mut app));

    write_a_note(&mut app, "B1", "And this");
    app.select("A1");
    app.commit_to_selection("edited");
    app.dispatch(actions::Save);

    assert_eq!(app.prompt_detail(), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited,b\n1,2\n");
    assert_eq!(note_text_at(&mut app, "A1").as_deref(), Some("Check this"));
}

#[gpui_kit::test]
fn a_note_deleted_before_the_save_is_not_asked_about(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    write_a_note(&mut app, "A1", "Check this");
    app.dispatch(actions::DeleteNote);
    assert_eq!(note_text_at(&mut app, "A1"), None);
    app.commit_to_selection("edited");

    app.dispatch(actions::Save);

    assert_eq!(app.prompt_detail(), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited,b\n1,2\n");
}

#[gpui_kit::test]
fn a_note_undone_before_the_save_is_not_asked_about(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    let mut app = open_text(cx, &path, CSV);
    write_a_note(&mut app, "A1", "Check this");
    app.undo();
    assert_eq!(note_text_at(&mut app, "A1"), None);
    app.commit_to_selection("edited");

    app.dispatch(actions::Save);

    assert_eq!(app.prompt_detail(), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited,b\n1,2\n");
}
