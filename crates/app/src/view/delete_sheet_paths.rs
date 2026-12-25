use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{SheetId, WorkbookId};

use super::harness::Harness;
use crate::actions;

fn two_sheets() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    book
}

fn active_id(app: &mut Harness<'_>) -> WorkbookId {
    app.update(|workspace, _| workspace.documents.active_id().unwrap())
}

fn sheet_names(app: &mut Harness<'_>, id: WorkbookId) -> Vec<String> {
    app.update(|workspace, _| {
        let document = workspace.documents.get(id).unwrap();
        let book = document.workbook().expect("no edit is running");
        book.sheets().into_iter().map(|sheet| sheet.name).collect()
    })
}

// A file whose opening began before the question shows itself while the question is open.
fn asked_while_another_opens(cx: &mut TestAppContext) -> (Harness<'_>, WorkbookId, WorkbookId) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("other.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet().set_name("Budget").unwrap();
    source.add_worksheet().set_name("Plan").unwrap();
    source.save(&path).unwrap();

    let mut app = Harness::open(cx, two_sheets());
    let asked = active_id(&mut app);
    app.update_in(|workspace, window, cx| {
        workspace.open_path(path, window, cx);
        workspace.delete_sheet(window, cx);
    });
    app.settle();
    assert!(app.update(|workspace, _| workspace.prompts.blocks_input()));
    let opened = active_id(&mut app);
    assert_ne!(opened, asked, "the file opened behind the question");
    (app, asked, opened)
}

#[gpui_kit::test]
fn the_sheet_is_deleted_in_the_workbook_the_question_was_about(cx: &mut TestAppContext) {
    let (mut app, asked, opened) = asked_while_another_opens(cx);
    app.answer_prompt(t!("button.delete"));
    assert_eq!(sheet_names(&mut app, opened), ["Budget", "Plan"]);
    assert_eq!(sheet_names(&mut app, asked), ["Sheet2"]);
    assert_eq!(active_id(&mut app), asked);
}

#[gpui_kit::test]
fn nothing_is_deleted_when_the_workbook_of_the_question_is_closed(cx: &mut TestAppContext) {
    let (mut app, asked, opened) = asked_while_another_opens(cx);
    app.update_in(|workspace, window, cx| workspace.finish_close(asked, window, cx));
    app.answer_prompt(t!("button.delete"));
    assert_eq!(sheet_names(&mut app, opened), ["Budget", "Plan"]);
}

// An edit queued before the question can end while it is open and move the sheets.
#[gpui_kit::test]
fn nothing_is_deleted_when_the_sheets_moved_during_the_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let asked = active_id(&mut app);
    app.dispatch(actions::DeleteSheet);
    app.update_in(|workspace, window, cx| {
        workspace.edit_document(asked, window, cx, |book| book.move_sheet(SheetId(0), 1))
    });
    app.answer_prompt(t!("button.delete"));
    assert_eq!(sheet_names(&mut app, asked), ["Sheet2", "Sheet1"]);
}
