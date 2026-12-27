use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;
use zenkai_types::{CellPos, Range, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::document::{SharedWorkbook, read_shared};
use crate::internal_clip::InternalClip;
use crate::visible_cells::CopyShape;

// Long enough for a copy of a few cells, short enough for a test that fails.
const READS_AT_MOST: Duration = Duration::from_secs(5);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Numbers in A1:A2 and C1:C2 of the first sheet. The second has two frozen rows and one frozen
// column, B4:C4 merged, row 6 hidden, a filter on A2:B8 and a number stored as text in A400.
fn two_sheets() -> Workbook {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let first = source.add_worksheet();
    for (row, column, number) in [(0, 0, 1.0), (1, 0, 2.0), (0, 2, 3.0), (1, 2, 4.0)] {
        first.write_number(row, column, number).unwrap();
    }
    let second = source.add_worksheet();
    second.set_freeze_panes(2, 1).unwrap();
    second
        .merge_range(3, 1, 3, 2, "merged", &rust_xlsxwriter::Format::new())
        .unwrap();
    second.set_row_hidden(5).unwrap();
    second.write_string(1, 0, "name").unwrap();
    second.write_string(1, 1, "size").unwrap();
    second.autofilter(1, 0, 7, 1).unwrap();
    second.write_string(399, 0, "5").unwrap();
    source.save(&path).unwrap();
    zenkai_engine::open_xlsx(&path).unwrap().workbook
}

fn shared(app: &mut Harness<'_>) -> SharedWorkbook {
    app.update(|workspace, _| workspace.documents.active().unwrap().shared_workbook())
}

fn copied_text(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, _| Some(workspace.clipboard_source.as_ref()?.text.clone()))
}

fn assert_shows_the_second_sheet(app: &mut Harness<'_>) {
    app.update(|workspace, cx| {
        let grid = workspace.grid.read(cx);
        assert_eq!(grid.runs_window().frozen_cols, 1);
        assert!(grid.merge_at(at("C4")).is_some());
        assert_eq!(grid.layout().row_height(at("A6").row), 0.0);
        assert!(grid.filter().is_some());
        assert!(workspace.filter_bar.is_some());
    });
}

#[gpui_kit::test]
fn a_copy_of_several_areas_ends_while_another_job_reads_the_workbook(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select_areas(&["A1:A1048576", "C1:C1048576"]);
    let workbook = shared(&mut app);
    let (started, reading) = mpsc::channel();
    let (stop, stopped) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let _reading = read_shared(&workbook);
        started.send(()).unwrap();
        stopped.recv_timeout(READS_AT_MOST).is_ok()
    });
    reading.recv().unwrap();

    app.dispatch(actions::Copy);

    assert_eq!(copied_text(&mut app).as_deref(), Some("1\t3\n2\t4"));
    let copied_meanwhile = stop.send(()).is_ok() && reader.join().unwrap();
    assert!(copied_meanwhile, "the copy waited for the other reader");
}

#[gpui_kit::test]
fn the_view_and_cells_scrolled_into_view_are_read_while_a_copy_runs(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let workbook = shared(&mut app);
    let (started, copying) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    // One copy after another under one lock, so one is running whatever the grid reads.
    let copies = std::thread::spawn(move || {
        let reading = read_shared(&workbook);
        let range = Range::parse_a1("A1:C2").unwrap();
        let never = AtomicBool::new(false);
        started.send(()).unwrap();
        while stopped.try_recv() == Err(mpsc::TryRecvError::Empty) {
            let shape = CopyShape::whole(range);
            InternalClip::copy(&reading, SheetId(0), range, shape, false, &never).unwrap();
        }
    });
    copying.recv().unwrap();

    app.dispatch(actions::NextSheet);
    assert_shows_the_second_sheet(&mut app);
    app.select("A400");
    let far_cell_is_read =
        app.update(|workspace, cx| workspace.grid.read(cx).number_as_text_at(at("A400")));

    drop(stop);
    copies.join().unwrap();
    assert!(far_cell_is_read);
}

#[gpui_kit::test]
fn an_edit_ends_the_copy_that_is_running_and_its_result_is_dropped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut app = Harness::open(cx, two_sheets());
    app.select_areas(&["A1:A1048576", "C1:C1048576"]);
    app.dispatch_unsettled(actions::Copy);
    let cancel = app.update(|workspace, _| workspace.running_copy.cancel());
    assert!(!cancel.load(Ordering::Relaxed));
    app.dispatch_unsettled(actions::ClearAll);
    assert!(cancel.load(Ordering::Relaxed));
    app.settle();
    assert_eq!(copied_text(&mut app), None);
    assert_eq!(["A1", "C2"].map(|a1| app.input(a1)), ["", ""]);
}

#[gpui_kit::test]
fn a_sheet_shown_while_the_workbook_is_busy_gets_its_view_once_it_is_free(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let workbook = shared(&mut app);
    let writing = workbook.write().unwrap();
    app.dispatch_unsettled(actions::NextSheet);
    drop(writing);
    app.settle();
    assert_shows_the_second_sheet(&mut app);
}
