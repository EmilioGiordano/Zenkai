use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;
use zenkai_types::{SheetId, SheetZoom};

use super::harness::Harness;
use crate::actions;
use crate::document::FileJob;

// Two sheets, the first at 150 % and the second at 70 %.
fn open_book<'a>(cx: &'a mut TestAppContext, directory: &Path) -> (Harness<'a>, PathBuf) {
    let path = directory.join("book.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    for percent in [150, 70] {
        source
            .add_worksheet()
            .set_zoom(percent)
            .write_number(0, 0, 1.0)
            .expect("a number fits the cell");
    }
    source.save(&path).expect("the file is written");
    let opened = zenkai_engine::open_xlsx(&path).expect("the file opens");
    let mut app = Harness::open(cx, opened.workbook);
    let on_disk = path.clone();
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().expect("it is loaded");
        document.path = Some(on_disk);
    });
    (app, path)
}

fn shown(app: &mut Harness<'_>) -> u16 {
    app.update(|workspace, cx| SheetZoom::from_factor(workspace.grid.read(cx).zoom()).percent())
}

fn dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().is_some_and(|d| d.dirty))
}

fn zooms(workbook: &Workbook) -> [u16; 2] {
    [0, 1].map(|sheet| workbook.zoom(SheetId(sheet)).percent())
}

fn in_file(path: &Path) -> [u16; 2] {
    zooms(
        &zenkai_engine::open_xlsx(path)
            .expect("the file opens")
            .workbook,
    )
}

#[gpui_kit::test]
fn each_sheet_opens_at_the_zoom_of_its_file_and_keeps_its_own(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let (mut app, _) = open_book(cx, directory.path());
    assert_eq!(shown(&mut app), 150);
    app.dispatch(actions::ZoomIn);
    assert_eq!(shown(&mut app), 160);
    app.dispatch(actions::NextSheet);
    assert_eq!(shown(&mut app), 70);
    app.dispatch(actions::ZoomReset);
    assert_eq!(shown(&mut app), 100);
    app.dispatch(actions::PreviousSheet);
    assert_eq!(shown(&mut app), 160);
    assert_eq!(app.with_workbook(|workbook, _| zooms(workbook)), [160, 100]);
}

#[gpui_kit::test]
fn an_edit_and_its_undo_leave_the_zoom_alone(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let (mut app, _) = open_book(cx, directory.path());
    app.dispatch(actions::ZoomOut);
    app.select("A1");
    app.commit_to_selection("5");
    assert_eq!(shown(&mut app), 140);
    app.dispatch(actions::ZoomOut);
    app.undo();
    assert_eq!(app.input("A1"), "1");
    assert_eq!(shown(&mut app), 130);
}

#[gpui_kit::test]
fn a_zoom_does_not_modify_the_workbook_and_the_next_save_writes_it(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let (mut app, path) = open_book(cx, directory.path());
    app.dispatch(actions::ZoomOut);
    assert!(!dirty(&mut app));
    assert_eq!(in_file(&path), [150, 70]);

    app.select("A1");
    app.commit_to_selection("5");
    app.dispatch(actions::Save);

    assert!(!dirty(&mut app));
    assert_eq!(in_file(&path), [140, 70]);
    assert_eq!(shown(&mut app), 140);
}

#[gpui_kit::test]
fn a_zoom_chosen_while_a_job_reads_the_workbook_is_saved(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let (mut app, path) = open_book(cx, directory.path());
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().expect("it is loaded");
        let shared = document.begin_read().expect("nothing is running");
        let reading = shared.read().expect("the lock is sound");
        document.set_zoom(SheetZoom::new(90).expect("a valid zoom"));
        assert_eq!(document.zoom().percent(), 90);
        assert_eq!(reading.zoom(SheetId(0)).percent(), 150);
    });
    app.dispatch(actions::Save);
    assert_eq!(in_file(&path), [90, 70]);
}

#[gpui_kit::test]
fn a_save_started_while_a_job_still_reads_the_workbook_has_the_zoom(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().expect("a temp folder");
    let (mut app, path) = open_book(cx, directory.path());
    let shared = app.update(|workspace, _| {
        let document = workspace.documents.active_mut().expect("it is loaded");
        document.begin_read().expect("nothing is running")
    });
    let reading = shared.read().expect("the lock is sound");
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().expect("it is loaded");
        document.set_zoom(SheetZoom::new(90).expect("a valid zoom"));
    });
    app.dispatch_unsettled(actions::Save);
    app.update(|workspace, _| {
        let document = workspace.documents.active().expect("it is loaded");
        assert_eq!(document.file_job(), FileJob::Saving);
    });
    assert_eq!(reading.zoom(SheetId(0)).percent(), 150);
    drop(reading);
    app.settle();
    assert_eq!(in_file(&path), [90, 70]);
}
