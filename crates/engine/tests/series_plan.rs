// Spec (#420): Fill Series is planned before anything is written. The plan gives the cells
// it writes, the filled cells it replaces and where it ends, refuses what it cannot write
// whole, skips the rows a filter hides and can be cancelled.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use zenkai_engine::{
    Engine, EngineError, SeriesIn, SeriesPlan, SeriesRefusal, SeriesRequest, SeriesType, Workbook,
};
use zenkai_types::{CellPos, ColIdx, Range, SheetId, ShownValues};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in cells {
        book.set_input(SHEET, pos(a1), text).unwrap();
    }
    book
}

fn request(a1: &str, series_in: SeriesIn, kind: SeriesType, stop: Option<f64>) -> SeriesRequest {
    SeriesRequest {
        range: range(a1),
        series_in,
        kind,
        step: 1.0,
        stop,
    }
}

fn plan(book: &Workbook, request: SeriesRequest) -> Result<SeriesPlan, EngineError> {
    book.plan_series(SHEET, request, &AtomicBool::new(false))
}

fn counts(plan: &SeriesPlan) -> (u64, u64, Option<Range>) {
    (plan.cells(), plan.occupied(), plan.written())
}

fn reach(plan: &SeriesPlan) -> (u32, CellPos, bool) {
    let reach = plan.reach().unwrap();
    (reach.lines, reach.last, reach.stopped)
}

fn refusal(book: &Workbook, request: SeriesRequest) -> SeriesRefusal {
    match plan(book, request) {
        Err(EngineError::Series(refusal)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

// Column A shows rows 2, 4 and 5; rows 3, 6 and 7 are hidden by the filter.
fn filtered(quantities: [&str; 6]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let names = ["x", "y", "x", "z", "Y", ""];
    let mut table = vec![vec!["Name".to_string(), "Qty".to_string()]];
    table.extend(
        names
            .iter()
            .zip(quantities)
            .map(|(name, qty)| vec![name.to_string(), qty.to_string()]),
    );
    book.set_inputs(SHEET, pos("A1"), &table).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    let shown = ShownValues {
        values: vec!["x".to_string(), "z".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(shown))
        .unwrap();
    book
}

#[test]
fn columns_count_written_and_replaced_cells_below_each_seed() {
    let book = book_with(&[("A1", "1"), ("B1", "10"), ("A3", "x"), ("B4", "y")]);
    let planned = plan(
        &book,
        request("A1:B4", SeriesIn::Columns, SeriesType::Linear, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (6, 2, Some(range("A2:B4"))));
    assert_eq!(reach(&planned), (2, pos("A4"), false));
}

#[test]
fn rows_count_written_and_replaced_cells_right_of_each_seed() {
    let book = book_with(&[("A1", "1"), ("A2", "5"), ("C2", "x")]);
    let planned = plan(
        &book,
        request("A1:D2", SeriesIn::Rows, SeriesType::Linear, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (6, 1, Some(range("B1:D2"))));
    assert_eq!(reach(&planned), (2, pos("D1"), false));
}

#[test]
fn rows_that_stop_at_different_columns_report_the_longest() {
    let book = book_with(&[("A1", "1"), ("A2", "3")]);
    let planned = plan(
        &book,
        request("A1:F2", SeriesIn::Rows, SeriesType::Linear, Some(4.0)),
    )
    .unwrap();
    assert_eq!(counts(&planned), (4, 0, Some(range("B1:D2"))));
    assert_eq!(reach(&planned), (2, pos("D1"), true));
}

#[test]
fn the_stop_value_is_the_last_value_written_and_never_passed() {
    let book = book_with(&[("A1", "1")]);
    let stop_at = |stop: f64| {
        plan(
            &book,
            request("A1:A10", SeriesIn::Columns, SeriesType::Linear, Some(stop)),
        )
        .unwrap()
    };
    let exact = stop_at(4.0);
    assert_eq!(counts(&exact), (3, 0, Some(range("A2:A4"))));
    assert_eq!(reach(&exact), (1, pos("A4"), true));
    assert_eq!(counts(&stop_at(4.5)).2, Some(range("A2:A4")));
    assert_eq!(counts(&stop_at(3.999)).2, Some(range("A2:A3")));
}

#[test]
fn one_cell_runs_to_the_last_value_not_past_the_stop() {
    let book = book_with(&[("A1", "1")]);
    let planned = plan(
        &book,
        SeriesRequest {
            step: 2.0,
            ..request("A1", SeriesIn::Columns, SeriesType::Linear, Some(6.0))
        },
    )
    .unwrap();
    assert_eq!(counts(&planned), (2, 0, Some(range("A2:A3"))));
    assert_eq!(reach(&planned), (1, pos("A3"), true));
}

#[test]
fn one_cell_whose_series_runs_off_the_sheet_is_refused() {
    let book = book_with(&[("A1", "1")]);
    let known = request("A1", SeriesIn::Rows, SeriesType::Linear, Some(20_000.0));
    assert_eq!(refusal(&book, known), SeriesRefusal::PastSheetEdge);
    let walked = SeriesRequest {
        step: 1.000_01,
        ..request("A1", SeriesIn::Rows, SeriesType::Growth, Some(2.0))
    };
    assert_eq!(refusal(&book, walked), SeriesRefusal::PastSheetEdge);
}

#[test]
fn a_million_cells_are_planned_and_one_more_is_refused() {
    let book = book_with(&[("A1", "1")]);
    let at_cap = plan(
        &book,
        request("A1:A1000001", SeriesIn::Columns, SeriesType::Linear, None),
    )
    .unwrap();
    assert_eq!(at_cap.cells(), 1_000_000);
    let past_cap = request("A1:A1000002", SeriesIn::Columns, SeriesType::Linear, None);
    assert_eq!(refusal(&book, past_cap), SeriesRefusal::TooManyCells);
}

#[test]
fn the_cap_counts_the_cells_of_every_line_together() {
    let book = book_with(&[("A1", "1"), ("B1", "1")]);
    let two_columns = request("A1:B600000", SeriesIn::Columns, SeriesType::Linear, None);
    assert_eq!(refusal(&book, two_columns), SeriesRefusal::TooManyCells);
}

#[test]
fn rows_a_filter_hides_are_neither_written_nor_counted_as_replaced() {
    let book = filtered(["1", "2", "3", "4", "5", "6"]);
    let planned = plan(
        &book,
        request("B2:B7", SeriesIn::Columns, SeriesType::Linear, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (2, 2, Some(range("B4:B5"))));
    assert_eq!(reach(&planned), (1, pos("B5"), false));
}

#[test]
fn a_cancel_is_seen_by_the_end_of_even_a_small_plan() {
    let book = book_with(&[("A1", "1"), ("A2", "2")]);
    let cancel = AtomicBool::new(true);
    for kind in [SeriesType::Linear, SeriesType::AutoFill] {
        let small = request("A1:A5", SeriesIn::Columns, kind, None);
        let planned = book.plan_series(SHEET, small, &cancel);
        assert!(matches!(planned, Err(EngineError::Cancelled)), "{kind:?}");
    }
}

#[test]
fn autofill_continues_from_the_cells_every_column_starts_with() {
    let book = book_with(&[
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("B1", "5"),
        ("B2", "6"),
    ]);
    let planned = plan(
        &book,
        request("A1:B6", SeriesIn::Columns, SeriesType::AutoFill, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (8, 1, Some(range("A3:B6"))));
    assert_eq!(reach(&planned), (2, pos("B6"), false));
}

#[test]
fn autofill_from_a_column_with_one_filled_cell_continues_every_column_from_one() {
    let book = book_with(&[("A1", "1"), ("A2", "2"), ("B1", "5")]);
    let planned = plan(
        &book,
        request("A1:B4", SeriesIn::Columns, SeriesType::AutoFill, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (6, 1, Some(range("A2:B4"))));
}

#[test]
fn autofill_along_rows_continues_right_of_the_filled_cells() {
    let book = book_with(&[("A1", "1"), ("B1", "2"), ("A2", "10"), ("B2", "20")]);
    let planned = plan(
        &book,
        request("A1:E2", SeriesIn::Rows, SeriesType::AutoFill, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (6, 0, Some(range("C1:E2"))));
    assert_eq!(reach(&planned), (2, pos("E2"), false));
}

#[test]
fn autofill_over_cells_that_are_all_filled_plans_nothing() {
    let book = book_with(&[("A1", "1"), ("A2", "2"), ("A3", "3")]);
    let planned = plan(
        &book,
        request("A1:A3", SeriesIn::Columns, SeriesType::AutoFill, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (0, 0, None));
    assert!(planned.reach().is_none());
}

#[test]
fn autofill_skips_the_rows_a_filter_hides() {
    let mut book = filtered(["1", "2", "3", "9", "5", "6"]);
    book.clear(SHEET, range("B3:B4")).unwrap();
    let planned = plan(
        &book,
        request("B2:B7", SeriesIn::Columns, SeriesType::AutoFill, None),
    )
    .unwrap();
    assert_eq!(counts(&planned), (2, 1, Some(range("B4:B5"))));
}

#[test]
fn autofill_plans_a_million_cells_and_refuses_one_more() {
    let book = book_with(&[("A1", "1")]);
    let at_cap = plan(
        &book,
        request("A1:A1000001", SeriesIn::Columns, SeriesType::AutoFill, None),
    )
    .unwrap();
    assert_eq!(at_cap.cells(), 1_000_000);
    let past_cap = request("A1:A1000002", SeriesIn::Columns, SeriesType::AutoFill, None);
    assert_eq!(refusal(&book, past_cap), SeriesRefusal::TooManyCells);
    let two_columns = book_with(&[("A1", "1"), ("B1", "1")]);
    let wide = request("A1:B600000", SeriesIn::Columns, SeriesType::AutoFill, None);
    assert_eq!(refusal(&two_columns, wide), SeriesRefusal::TooManyCells);
}
