use std::path::PathBuf;

use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;

use super::harness::Harness;
use crate::actions;
use crate::session::FileRecord;

fn book_on_disk(directory: &std::path::Path) -> (Workbook, PathBuf) {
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

fn recorded_tab(app: &mut Harness<'_>) -> FileRecord {
    app.update(|workspace, _| {
        workspace
            .saved_session
            .clone()
            .expect("the session was recorded")
            .spaces
            .into_iter()
            .flat_map(|space| space.files)
            .next()
            .expect("the workbook is listed")
    })
}

#[gpui_kit::test]
fn saving_records_the_tab_clean_without_the_recovery_copy_or_the_old_file_stamp(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let (book, path) = book_on_disk(directory.path());
    let mut app = Harness::open(cx, book);
    app.update(|workspace, _| {
        workspace.recovery_dir = Some(directory.path().join("recovery"));
        let id = workspace.documents.active_id().expect("a workbook is open");
        let document = workspace.documents.get_mut(id).expect("it is loaded");
        document.path = Some(path);
    });
    app.select("A1");
    app.commit_to_selection("2");
    app.update(|workspace, cx| {
        let id = workspace.documents.active_id().expect("a workbook is open");
        let document = workspace.documents.get_mut(id).expect("it is loaded");
        assert!(document.dirty);
        document.set_autosaved_at(Some(document.edit_count()));
        workspace.persist_session(cx);
    });
    let before = recorded_tab(&mut app);
    assert!(before.dirty && before.recovery.is_some() && before.file_modified.is_some());

    app.dispatch(actions::Save);

    let after = recorded_tab(&mut app);
    assert!(!after.dirty);
    assert_eq!(after.recovery, None);
    assert_eq!(after.file_modified, None);
}
