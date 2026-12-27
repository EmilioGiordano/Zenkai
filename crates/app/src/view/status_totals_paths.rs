use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range, SheetId};

use super::harness::Harness;
use crate::stats::{OUTDATED_SHOWN, StatsJob};

const SHEET: SheetId = SheetId(0);
const COLUMN_A: &str = "A1:A1048576";
const COLUMN_B: &str = "B1:B1048576";
const WHOLE_SHEET: &str = "A1:XFD1048576";

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A handful of filled cells down to the last row: the sheet is as tall as any, not as full.
fn tall() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "1"),
        ("B1", "10"),
        ("A2", "text"),
        ("A600000", "2"),
        ("B600000", "=1/0"),
        ("A1048576", "4"),
        ("B1048576", "20"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn totals(app: &mut Harness<'_>) -> Option<(u64, f64)> {
    app.update(|workspace, _| workspace.stats.map(|stats| (stats.count, stats.sum)))
}

#[gpui_kit::test]
fn a_whole_column_over_a_million_rows_has_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[COLUMN_A]);
    assert_eq!(totals(&mut app), Some((4, 7.0)));
}

#[gpui_kit::test]
fn several_whole_columns_over_a_million_rows_have_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[COLUMN_A, COLUMN_B, "A1:XFD1"]);
    assert_eq!(totals(&mut app), Some((9, 48.0)));
}

#[gpui_kit::test]
fn the_whole_sheet_over_a_million_rows_has_totals(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&[WHOLE_SHEET]);
    assert_eq!(totals(&mut app), Some((7, 37.0)));
}

// The totals are asked for and not made yet: nothing runs until the test settles.
fn select_unsettled(app: &mut Harness<'_>, area: &str) {
    let area = Range::parse_a1(area).unwrap();
    app.update(|workspace, cx| {
        let grid = workspace.grid.clone();
        grid.update(cx, |grid, cx| grid.select(area.start, area.end, cx));
    });
}

#[gpui_kit::test]
fn a_selection_made_before_the_totals_end_gets_its_own(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    select_unsettled(&mut app, WHOLE_SHEET);
    select_unsettled(&mut app, COLUMN_A);
    select_unsettled(&mut app, COLUMN_B);
    app.settle();
    assert_eq!(totals(&mut app), Some((3, 30.0)));
    select_unsettled(&mut app, WHOLE_SHEET);
    select_unsettled(&mut app, "A1:A2");
    app.settle();
    assert_eq!(totals(&mut app), Some((2, 1.0)));
}

#[gpui_kit::test]
fn an_edit_made_before_the_totals_end_is_in_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    select_unsettled(&mut app, COLUMN_A);
    app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, |book| book.set_input(SHEET, at("A5"), "100"));
        assert!(
            workspace
                .stats_cancel
                .load(std::sync::atomic::Ordering::Relaxed)
        );
    });
    app.settle();
    assert_eq!(totals(&mut app), Some((5, 107.0)));
}

#[gpui_kit::test]
fn another_sheet_shown_before_the_totals_end_gets_its_own(cx: &mut TestAppContext) {
    let mut book = tall();
    let other = book.add_sheet().unwrap();
    book.set_input(other, at("A1"), "5").unwrap();
    book.set_input(other, at("A2"), "6").unwrap();
    let mut app = Harness::open(cx, book);
    select_unsettled(&mut app, WHOLE_SHEET);
    app.update_in(|workspace, window, cx| workspace.switch_sheet(other, window, cx));
    select_unsettled(&mut app, COLUMN_A);
    app.settle();
    assert_eq!(totals(&mut app), Some((2, 11.0)));
}

#[gpui_kit::test]
fn the_totals_before_stay_a_moment_and_then_leave_the_bar(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&["A1:B1"]);
    // As if a job were still running, so the totals of the next selection do not come.
    app.update(|workspace, _| workspace.stats_job = StatsJob::Running);
    app.select_areas(&[COLUMN_A]);
    assert_eq!(totals(&mut app), Some((2, 11.0)));
    app.advance(OUTDATED_SHOWN);
    assert_eq!(totals(&mut app), None);
}

#[gpui_kit::test]
fn new_totals_outlive_the_moment_the_ones_before_were_shown(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tall());
    app.select_areas(&["A1:B1"]);
    app.select_areas(&[COLUMN_A]);
    app.advance(OUTDATED_SHOWN);
    assert_eq!(totals(&mut app), Some((4, 7.0)));
}

#[gpui_kit::test]
fn a_column_is_copied_while_its_totals_are_being_made(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "1").unwrap();
    let mut app = Harness::open(cx, book);
    select_unsettled(&mut app, COLUMN_A);
    let shared = app.update(|workspace, _| workspace.documents.active().unwrap().shared_workbook());
    let read = shared.read().unwrap();
    app.update(|workspace, cx| workspace.copy(false, cx));
    drop(read);
    app.settle();
    assert!(app.notice_texts().is_empty());
    assert!(app.update(|workspace, _| workspace.clipboard_source.is_some()));
}
