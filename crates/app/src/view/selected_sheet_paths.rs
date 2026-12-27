use std::path::Path;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::SheetId;

use super::harness::Harness;
use crate::actions;

fn open_file<'a>(cx: &'a mut TestAppContext, path: &Path) -> Harness<'a> {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| workspace.open_path(path.to_path_buf(), window, cx));
    app.settle();
    app
}

fn shown(app: &mut Harness<'_>) -> SheetId {
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().unwrap();
        workspace.documents.get(id).unwrap().sheet
    })
}

fn is_edited(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().unwrap();
        workspace.documents.get(id).unwrap().dirty
    })
}

#[gpui_kit::test]
fn a_file_opens_on_the_sheet_it_was_saved_on(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("four.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    for name in ["One", "Two", "Three", "Four"] {
        source.add_worksheet().set_name(name).unwrap();
    }
    source.worksheet_from_index(1).unwrap().set_active(true);
    source.save(&path).unwrap();

    let mut app = open_file(cx, &path);
    assert_eq!(shown(&mut app), SheetId(1));
    app.dispatch(actions::NextSheet);
    app.dispatch(actions::NextSheet);
    assert_eq!(shown(&mut app), SheetId(3));
    assert!(!is_edited(&mut app), "another tab is no edit");
    app.select("A1");
    app.commit_to_selection("7");
    app.dispatch(actions::Save);
    app.settle();
    assert!(!is_edited(&mut app), "the save went through");

    app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        workspace.finish_close(id, window, cx);
        workspace.open_path(path.clone(), window, cx);
    });
    app.settle();
    assert_eq!(app.input("A1"), "7");
    assert_eq!(shown(&mut app), SheetId(3));
}
