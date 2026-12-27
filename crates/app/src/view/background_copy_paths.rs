use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::{Action, ClipboardItem, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::calm_panels_paths::focus_grid;
use super::harness::Harness;
use crate::actions;
use crate::close_prompt::ClosePlan;
use crate::document::{SharedWorkbook, read_shared};

// Long enough for a copy of a few cells, short enough for a test that fails.
const READS_AT_MOST: Duration = Duration::from_secs(5);

const COPY_CANCELLED: &str = "The copy was cancelled because the workbook changed. Copy again.";
const PASTE_CANCELLED: &str = "Paste cancelled. Nothing changed.";

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Numbers in A1:A2 and C1:C2 of the first sheet. The second has two frozen rows and one frozen
// column, B4:C4 merged, row 6 hidden and a filter on A2:B8.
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
    assert_eq!(app.notice_texts(), [COPY_CANCELLED]);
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

// 1 to 6,000 in A1:A6000, too many cells to copy at once, and a second sheet.
fn long_column() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (1..=6_000).map(|row: u32| vec![row.to_string()]).collect();
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    book.add_sheet().unwrap();
    book
}

fn on_the_clipboard(app: &mut Harness<'_>) -> Option<String> {
    app.update(|_, cx| cx.read_from_clipboard()?.text())
}

// Leaves the copy running, unlike `Harness::select`.
fn move_to(app: &mut Harness<'_>, a1: &str) {
    app.update(|workspace, cx| {
        workspace
            .grid
            .update(cx, |grid, cx| grid.select(at(a1), at(a1), cx))
    });
}

// A long column on its way to the clipboard, which still holds the text of another program.
fn copying(cx: &mut TestAppContext, command: impl Action) -> Harness<'_> {
    let mut app = Harness::open(cx, long_column());
    app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("older".to_string())));
    focus_grid(&mut app);
    app.select("A1:A6000");
    app.dispatch_unsettled(command);
    assert_eq!(on_the_clipboard(&mut app).as_deref(), Some("older"));
    app
}

#[gpui_kit::test]
fn a_whole_column_with_few_cells_is_copied_at_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.select("A1:A1048576");
    app.dispatch_unsettled(actions::Copy);
    assert_eq!(on_the_clipboard(&mut app).as_deref(), Some("1\n2"));
}

#[gpui_kit::test]
fn a_large_copy_of_one_area_reaches_the_clipboard_when_it_ends(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    app.settle();
    let text = on_the_clipboard(&mut app).unwrap();
    assert_eq!(text.lines().count(), 6_000);
    assert_eq!(copied_text(&mut app), Some(text));
}

#[gpui_kit::test]
fn a_paste_waits_for_the_copy_and_runs_once_where_it_was_pressed(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::Paste);
    app.dispatch_unsettled(actions::Paste);
    move_to(&mut app, "E1");
    app.settle();
    assert_eq!(
        ["C1", "C6000", "E1"].map(|a1| app.input(a1)),
        ["1", "6000", ""]
    );
    app.dispatch(actions::Undo);
    assert_eq!(app.input("C1"), "");
}

#[gpui_kit::test]
fn paste_values_waits_for_the_copy(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::PasteValues);
    app.settle();
    assert_eq!(["C1", "C6000"].map(|a1| app.input(a1)), ["1", "6000"]);
}

#[gpui_kit::test]
fn paste_special_opens_with_the_new_copy_where_it_was_pressed(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::PasteSpecial);
    move_to(&mut app, "E1");
    app.settle();
    assert!(app.update(|workspace, _| workspace.paste_special.is_some()));
    app.dispatch(actions::ApplyPasteSpecial);
    assert_eq!(["C1", "E1"].map(|a1| app.input(a1)), ["1", ""]);
}

#[gpui_kit::test]
fn a_paste_waits_for_a_copy_of_several_areas(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("older".to_string())));
    app.select_areas(&["A1:A1048576", "C1:C1048576"]);
    app.dispatch_unsettled(actions::Copy);
    move_to(&mut app, "E1");
    app.dispatch_unsettled(actions::Paste);
    app.settle();
    assert_eq!(["E1", "F2"].map(|a1| app.input(a1)), ["1", "4"]);
}

#[gpui_kit::test]
fn escape_drops_the_paste_that_waits_and_keeps_the_copy(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::Paste);
    app.dispatch_unsettled(zenkai_grid::Cancel);
    app.settle();
    assert_eq!(app.input("C1"), "");
    assert!(copied_text(&mut app).is_some());
}

#[gpui_kit::test]
fn another_sheet_drops_the_paste_that_waits_and_says_so(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::Paste);
    app.dispatch_unsettled(actions::NextSheet);
    app.dispatch_unsettled(actions::PreviousSheet);
    app.settle();
    assert_eq!(app.input("C1"), "");
    assert_eq!(app.notice_texts(), [PASTE_CANCELLED]);
    assert!(copied_text(&mut app).is_some());
}

#[gpui_kit::test]
fn an_edit_drops_the_copy_and_the_paste_that_waits(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::Paste);
    app.dispatch_unsettled(actions::ToggleBold);
    app.settle();
    assert_eq!(app.input("C1"), "");
    assert_eq!(on_the_clipboard(&mut app).as_deref(), Some("older"));
    assert_eq!(app.notice_texts(), [COPY_CANCELLED]);
}

#[gpui_kit::test]
fn a_cut_clears_its_cells_only_when_the_paste_that_waits_runs(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Cut);
    assert_eq!(app.input("A1"), "1");
    move_to(&mut app, "C1");
    app.dispatch_unsettled(actions::Paste);
    assert_eq!(app.input("A1"), "1");
    app.settle();
    let moved = ["A1", "A6000", "C1", "C6000"].map(|a1| app.input(a1));
    assert_eq!(moved, ["", "", "1", "6000"]);
}

#[gpui_kit::test]
fn an_edit_before_a_cut_ends_cancels_it(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Cut);
    app.dispatch_unsettled(actions::ToggleBold);
    app.settle();
    move_to(&mut app, "C1");
    app.dispatch(actions::Paste);
    assert_eq!(["A1", "C1"].map(|a1| app.input(a1)), ["1", "older"]);
}

#[gpui_kit::test]
fn a_copy_ends_in_the_workbook_the_user_went_to(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    app.dispatch_unsettled(actions::NewWorkbook);
    app.dispatch_unsettled(actions::Paste);
    app.settle();
    assert_eq!(["A1", "A6000"].map(|a1| app.input(a1)), ["1", "6000"]);
}

#[gpui_kit::test]
fn a_copy_ends_after_its_workbook_is_closed(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    app.dispatch_unsettled(actions::CloseDocument);
    app.settle();
    let text = on_the_clipboard(&mut app).unwrap();
    assert_eq!(text.lines().count(), 6_000);
}

#[gpui_kit::test]
fn text_is_not_pasted_in_a_field_while_a_copy_runs(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    app.dispatch_unsettled(gpui_kit::component::input::Paste);
    let refusal = "Still copying. Paste again when it ends.";
    assert_eq!(app.notice_texts(), [refusal]);
}

#[gpui_kit::test]
fn the_app_closes_once_the_copy_is_on_the_clipboard(cx: &mut TestAppContext) {
    let mut app = copying(cx, actions::Copy);
    let ready_to_close = |app: &mut Harness<'_>| {
        app.update(|workspace, cx| {
            let plan = ClosePlan::default();
            workspace.begin_recovery_writes(&plan, cx).is_some()
        })
    };
    assert!(!ready_to_close(&mut app));
    app.settle();
    assert!(ready_to_close(&mut app));
}
