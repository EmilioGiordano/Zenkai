// Spec: a CSV holds one sheet, so a workbook that has more stays unsaved after a save over it.
use std::path::Path;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;

use super::harness::Harness;
use crate::actions;

const CSV: &str = "a,b\n1,2\n";

fn open_text<'a>(cx: &'a mut TestAppContext, path: &Path, text: &str) -> Harness<'a> {
    std::fs::write(path, text).unwrap();
    let path = path.to_path_buf();
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in_window(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.update_in_window(|workspace, window, cx| workspace.confirm_csv_import(window, cx));
    assert_eq!(app.input("A1"), "a");
    app
}

// Leaves the sheet of the file on screen.
fn type_in_a_new_sheet(app: &mut Harness<'_>, text: &str) {
    app.dispatch(actions::NewSheet);
    assert_eq!(app.input("A1"), "");
    app.select("A1");
    app.commit_to_selection(text);
    app.dispatch(actions::PreviousSheet);
    assert_eq!(app.input("A1"), "a");
}

fn asks_to_close(app: &mut Harness<'_>) -> bool {
    app.dispatch(actions::CloseDocument);
    app.update(|workspace, _| workspace.close_dialog.is_some())
}

// Issue 1187: the workbook closed without a question and the other sheet was lost.
#[gpui_kit::test]
fn closing_a_csv_saved_with_another_sheet_asks(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = open_text(cx, &directory.path().join("book.csv"), CSV);
    type_in_a_new_sheet(&mut app, "kept");

    app.dispatch(actions::Save);
    app.answer_prompt(t!("button.keep_csv"));

    assert!(asks_to_close(&mut app));
}
