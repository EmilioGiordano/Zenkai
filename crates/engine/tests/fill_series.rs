// Spec (#420): Home > Fill > Series fills rows or columns from their first cell as a Linear,
// Growth, Date (day, weekday, month, year) or AutoFill series, with a step and a stop value,
// refuses what it cannot do with a typed reason, can be cancelled while it is built and is
// one undo step. Expected values are the reference table of docs/design/fill-series.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use zenkai_engine::{
    DateUnit, Engine, EngineError, SeriesIn, SeriesPlan, SeriesRefusal, SeriesRequest, SeriesType,
    Workbook, open_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, SheetId, ShownValues};

const SHEET: SheetId = SheetId(0);
const JAN_15_2026: f64 = 46_037.0;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn request(
    a1: &str,
    series_in: SeriesIn,
    kind: SeriesType,
    step: f64,
    stop: Option<f64>,
) -> SeriesRequest {
    SeriesRequest {
        range: range(a1),
        series_in,
        kind,
        step,
        stop,
    }
}

fn down(a1: &str, kind: SeriesType, step: f64, stop: Option<f64>) -> SeriesRequest {
    request(a1, SeriesIn::Columns, kind, step, stop)
}

fn fill(book: &mut Workbook, request: SeriesRequest) -> Result<SeriesPlan, EngineError> {
    book.fill_series(SHEET, request, &AtomicBool::new(false), &AtomicU64::new(0))
}

fn refusal(book: &mut Workbook, request: SeriesRequest) -> SeriesRefusal {
    match fill(book, request) {
        Err(EngineError::Series(refusal)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn numbers(book: &Workbook, a1: &str) -> Vec<Option<f64>> {
    range(a1)
        .positions()
        .map(|at| book.cell(SHEET, at).number)
        .collect()
}

fn inputs(book: &Workbook, a1: &str) -> Vec<String> {
    range(a1)
        .positions()
        .map(|at| book.input(SHEET, at))
        .collect()
}

fn some(values: &[f64]) -> Vec<Option<f64>> {
    values.iter().copied().map(Some).collect()
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in cells {
        book.set_input(SHEET, pos(a1), text).unwrap();
    }
    book
}

#[test]
fn linear_adds_the_step_down_the_selection() {
    let mut book = book_with(&[("A1", "1")]);
    fill(&mut book, down("A1:A6", SeriesType::Linear, 2.0, None)).unwrap();
    assert_eq!(
        numbers(&book, "A1:A6"),
        some(&[1.0, 3.0, 5.0, 7.0, 9.0, 11.0])
    );
}

#[test]
fn a_stop_value_inside_the_selection_ends_the_series_there() {
    let mut book = book_with(&[("A1", "1")]);
    let plan = fill(&mut book, down("A1:A6", SeriesType::Linear, 2.0, Some(8.0))).unwrap();
    assert_eq!(inputs(&book, "A1:A6"), ["1", "3", "5", "7", "", ""]);
    let reach = plan.reach().unwrap();
    assert_eq!(
        (reach.lines, reach.last, reach.stopped),
        (1, pos("A4"), true)
    );
}

#[test]
fn a_negative_decimal_step_counts_down() {
    let mut book = book_with(&[("A1", "10")]);
    fill(&mut book, down("A1:A5", SeriesType::Linear, -2.5, None)).unwrap();
    assert_eq!(numbers(&book, "A1:A5"), some(&[10.0, 7.5, 5.0, 2.5, 0.0]));
}

#[test]
fn one_cell_runs_past_the_selection_to_the_stop_value() {
    let mut book = book_with(&[("A1", "1")]);
    let plan = fill(&mut book, down("A1", SeriesType::Linear, 1.0, Some(5.0))).unwrap();
    assert_eq!(
        numbers(&book, "A1:A6"),
        [Some(1.0), Some(2.0), Some(3.0), Some(4.0), Some(5.0), None]
    );
    assert_eq!(plan.written(), Some(range("A2:A5")));
    assert_eq!(plan.reach().unwrap().last, pos("A5"));
}

#[test]
fn rows_fill_each_row_from_its_first_cell() {
    let mut book = book_with(&[("A1", "5"), ("A2", "1")]);
    fill(
        &mut book,
        request("A1:F2", SeriesIn::Rows, SeriesType::Linear, 10.0, None),
    )
    .unwrap();
    assert_eq!(
        numbers(&book, "A1:F1"),
        some(&[5.0, 15.0, 25.0, 35.0, 45.0, 55.0])
    );
    assert_eq!(
        numbers(&book, "A2:F2"),
        some(&[1.0, 11.0, 21.0, 31.0, 41.0, 51.0])
    );
}

#[test]
fn other_selected_cells_are_replaced_and_counted_for_the_warning() {
    let mut book = book_with(&[("A1", "1"), ("A2", "5")]);
    let plan = book
        .plan_series(
            SHEET,
            down("A1:A4", SeriesType::Linear, 1.0, None),
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!(
        (plan.cells(), plan.occupied(), plan.written()),
        (3, 1, Some(range("A2:A4")))
    );
    assert_eq!(inputs(&book, "A2"), ["5"]);
    fill(&mut book, down("A1:A4", SeriesType::Linear, 1.0, None)).unwrap();
    assert_eq!(numbers(&book, "A1:A4"), some(&[1.0, 2.0, 3.0, 4.0]));
}

#[test]
fn growth_multiplies_by_the_step() {
    let mut book = book_with(&[("A1", "2"), ("B1", "2"), ("C1", "80")]);
    fill(&mut book, down("A1:A6", SeriesType::Growth, 3.0, None)).unwrap();
    fill(
        &mut book,
        down("B1:B6", SeriesType::Growth, 3.0, Some(100.0)),
    )
    .unwrap();
    fill(&mut book, down("C1:C5", SeriesType::Growth, 0.5, None)).unwrap();
    assert_eq!(
        numbers(&book, "A1:A6"),
        some(&[2.0, 6.0, 18.0, 54.0, 162.0, 486.0])
    );
    assert_eq!(inputs(&book, "B1:B6"), ["2", "6", "18", "54", "", ""]);
    assert_eq!(
        numbers(&book, "C1:C5"),
        some(&[80.0, 40.0, 20.0, 10.0, 5.0])
    );
}

fn dated(unit: DateUnit, step: f64, stop: Option<f64>, rows: u32) -> Workbook {
    let mut book = book_with(&[("A1", "1/15/2026")]);
    let selection = format!("A1:A{rows}");
    fill(
        &mut book,
        down(&selection, SeriesType::Date(unit), step, stop),
    )
    .unwrap();
    book
}

#[test]
fn date_by_day_adds_days_and_keeps_the_date_format() {
    let book = dated(DateUnit::Day, 1.0, None, 5);
    let first = JAN_15_2026;
    assert_eq!(
        numbers(&book, "A1:A5"),
        some(&[first, first + 1.0, first + 2.0, first + 3.0, first + 4.0])
    );
    assert_eq!(
        book.cell(SHEET, pos("A5")).style.num_fmt,
        book.cell(SHEET, pos("A1")).style.num_fmt
    );
}

#[test]
fn date_by_weekday_skips_the_weekend() {
    let book = dated(DateUnit::Weekday, 1.0, None, 5);
    let first = JAN_15_2026;
    assert_eq!(
        numbers(&book, "A1:A5"),
        some(&[first, first + 1.0, first + 4.0, first + 5.0, first + 6.0])
    );
}

#[test]
fn date_by_month_and_year_keep_the_day() {
    let months = dated(DateUnit::Month, 1.0, None, 5);
    assert_eq!(
        numbers(&months, "A1:A5"),
        some(&[JAN_15_2026, 46_068.0, 46_096.0, 46_127.0, 46_157.0])
    );
    let years = dated(DateUnit::Year, 1.0, None, 5);
    assert_eq!(
        numbers(&years, "A1:A5"),
        some(&[JAN_15_2026, 46_402.0, 46_767.0, 47_133.0, 47_498.0])
    );
}

// EDATE's clamping, deliberately: 31 January steps to 28 February and back to 31 March.
#[test]
fn date_by_month_from_the_31st_clamps_as_edate() {
    let mut book = book_with(&[("A1", "1/31/2026")]);
    fill(
        &mut book,
        down("A1:A3", SeriesType::Date(DateUnit::Month), 1.0, None),
    )
    .unwrap();
    // 2026-01-31, 2026-02-28, 2026-03-31.
    assert_eq!(
        numbers(&book, "A1:A3"),
        some(&[46_053.0, 46_081.0, 46_112.0])
    );
}

#[test]
fn date_by_year_from_29_february_clamps_to_the_28th() {
    let mut book = book_with(&[("A1", "2/29/2024")]);
    fill(
        &mut book,
        down("A1:A3", SeriesType::Date(DateUnit::Year), 1.0, None),
    )
    .unwrap();
    // 2024-02-29, 2025-02-28, 2026-02-28.
    assert_eq!(
        numbers(&book, "A1:A3"),
        some(&[45_351.0, 45_716.0, 46_081.0])
    );
}

#[test]
fn a_date_stop_value_ends_on_the_last_date_not_past_it() {
    let book = dated(DateUnit::Day, 7.0, Some(46_065.0), 8);
    assert_eq!(
        numbers(&book, "A1:A8"),
        [
            Some(JAN_15_2026),
            Some(46_044.0),
            Some(46_051.0),
            Some(46_058.0),
            Some(46_065.0),
            None,
            None,
            None
        ]
    );
}

#[test]
fn autofill_does_what_a_drag_over_the_selection_does() {
    let mut book = book_with(&[("A1", "1"), ("A2", "2"), ("B1", "5"), ("C1", "Item 1")]);
    fill(&mut book, down("A1:A6", SeriesType::AutoFill, 1.0, None)).unwrap();
    fill(&mut book, down("B1:B4", SeriesType::AutoFill, 1.0, None)).unwrap();
    fill(&mut book, down("C1:C4", SeriesType::AutoFill, 1.0, None)).unwrap();
    assert_eq!(inputs(&book, "A1:A6"), ["1", "2", "3", "4", "5", "6"]);
    assert_eq!(inputs(&book, "B1:B4"), ["5", "5", "5", "5"]);
    assert_eq!(
        inputs(&book, "C1:C4"),
        ["Item 1", "Item 2", "Item 3", "Item 4"]
    );
}

#[test]
fn autofill_continues_a_formula() {
    let mut book = book_with(&[("A1", "=ROW()*2")]);
    fill(&mut book, down("A1:A3", SeriesType::AutoFill, 1.0, None)).unwrap();
    assert_eq!(numbers(&book, "A1:A3"), some(&[2.0, 4.0, 6.0]));
}

#[test]
fn columns_that_stop_at_different_rows_report_the_longest() {
    let mut book = book_with(&[("A1", "1"), ("B1", "3"), ("C1", "4")]);
    let plan = fill(&mut book, down("A1:C6", SeriesType::Linear, 1.0, Some(5.0))).unwrap();
    assert_eq!(inputs(&book, "A5:C5"), ["5", "", ""]);
    assert_eq!(inputs(&book, "B3:C3"), ["5", ""]);
    assert_eq!(inputs(&book, "C2"), ["5"]);
    let reach = plan.reach().unwrap();
    assert_eq!((reach.lines, reach.last), (3, pos("A5")));
    assert_eq!(plan.written(), Some(range("A2:C5")));
}

#[test]
fn rows_a_filter_hides_are_skipped_and_take_no_step() {
    let mut book = Workbook::new_empty().unwrap();
    let table: Vec<Vec<String>> = [
        ["Name", "Qty"],
        ["x", "1"],
        ["y", "2"],
        ["x", "3"],
        ["z", "4"],
        ["Y", "5"],
        ["", "6"],
    ]
    .iter()
    .map(|row| row.iter().map(|cell| cell.to_string()).collect())
    .collect();
    book.set_inputs(SHEET, pos("A1"), &table).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    let shown = ShownValues {
        values: vec!["x".to_string(), "z".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, ColIdx::clamped(0), Some(shown))
        .unwrap();
    let plan = fill(&mut book, down("B2:B7", SeriesType::Linear, 10.0, None)).unwrap();
    assert_eq!(inputs(&book, "B2:B7"), ["1", "2", "11", "21", "5", "6"]);
    assert_eq!(plan.cells(), 2);
}

#[test]
fn a_fill_is_one_undo_step_that_restores_what_was_replaced() {
    let mut book = book_with(&[("A1", "1"), ("A3", "kept")]);
    fill(&mut book, down("A1:A4", SeriesType::Linear, 1.0, None)).unwrap();
    assert_eq!(inputs(&book, "A1:A4"), ["1", "2", "3", "4"]);
    book.undo().unwrap();
    assert_eq!(inputs(&book, "A1:A4"), ["1", "", "kept", ""]);
    book.redo().unwrap();
    assert_eq!(inputs(&book, "A1:A4"), ["1", "2", "3", "4"]);
}

#[test]
fn a_stop_value_equal_to_the_first_value_changes_nothing_and_adds_no_undo_step() {
    let mut book = book_with(&[("B9", "x"), ("A1", "3")]);
    let plan = fill(&mut book, down("A1:A4", SeriesType::Linear, 1.0, Some(3.0))).unwrap();
    assert_eq!((plan.cells(), plan.written()), (0, None));
    book.undo().unwrap();
    assert_eq!(inputs(&book, "A1"), [""]);
    assert_eq!(inputs(&book, "B9"), ["x"]);
}

#[test]
fn a_cancel_while_building_writes_nothing() {
    let mut book = book_with(&[("A1", "1")]);
    let cancel = AtomicBool::new(true);
    let progress = AtomicU64::new(0);
    let request = down("A1:A10000", SeriesType::Linear, 1.0, None);
    let result = book.fill_series(SHEET, request, &cancel, &progress);
    assert!(matches!(result, Err(EngineError::Cancelled)));
    assert_eq!(inputs(&book, "A2:A3"), ["", ""]);
    book.undo().unwrap();
    assert_eq!(inputs(&book, "A1"), [""]);
}

#[test]
fn progress_counts_every_value_built() {
    let mut book = book_with(&[("A1", "1")]);
    let progress = AtomicU64::new(0);
    let request = down("A1:A10000", SeriesType::Linear, 1.0, None);
    book.fill_series(SHEET, request, &AtomicBool::new(false), &progress)
        .unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), 9_999);
    assert_eq!(numbers(&book, "A10000"), [Some(10_000.0)]);
}

#[test]
fn one_cell_without_a_stop_value_is_refused() {
    let mut book = book_with(&[("A1", "1")]);
    let request = down("A1", SeriesType::Linear, 1.0, None);
    assert_eq!(refusal(&mut book, request), SeriesRefusal::StopNeeded);
}

#[test]
fn a_stop_value_the_step_never_reaches_is_refused() {
    let mut book = book_with(&[("A1", "10")]);
    let away = down("A1:A5", SeriesType::Linear, 1.0, Some(0.0));
    assert_eq!(refusal(&mut book, away), SeriesRefusal::Unreachable);
    let still = down("A1", SeriesType::Linear, 0.0, Some(20.0));
    assert_eq!(refusal(&mut book, still), SeriesRefusal::Unreachable);
    let still_growth = down("A1", SeriesType::Growth, 1.0, Some(20.0));
    assert_eq!(refusal(&mut book, still_growth), SeriesRefusal::Unreachable);
    assert_eq!(inputs(&book, "A2"), [""]);
}

#[test]
fn first_cells_that_cannot_start_a_series_are_refused_by_kind() {
    let mut book = book_with(&[("B1", "abc"), ("C1", "#N/A"), ("D1", "=1+1")]);
    let linear = |a1: &str| down(a1, SeriesType::Linear, 1.0, None);
    assert_eq!(
        refusal(&mut book, linear("A1:A3")),
        SeriesRefusal::SeedEmpty(pos("A1"))
    );
    assert_eq!(
        refusal(&mut book, linear("B1:B3")),
        SeriesRefusal::SeedText(pos("B1"))
    );
    assert!(matches!(
        refusal(&mut book, linear("C1:C3")),
        SeriesRefusal::SeedError { cell, error } if cell == pos("C1") && error == "#N/A"
    ));
    assert_eq!(
        refusal(&mut book, linear("D1:D3")),
        SeriesRefusal::SeedFormula(pos("D1"))
    );
    assert_eq!(inputs(&book, "B2:D2"), ["", "", ""]);
}

#[test]
fn more_than_a_million_cells_are_refused_before_anything_is_written() {
    let mut book = book_with(&[("A1", "1")]);
    let column = Range::new(
        pos("A1"),
        CellPos::new(zenkai_types::RowIdx::LAST, ColIdx::clamped(0)),
    );
    let request = SeriesRequest {
        range: column,
        series_in: SeriesIn::Columns,
        kind: SeriesType::Linear,
        step: 1.0,
        stop: None,
    };
    assert_eq!(refusal(&mut book, request), SeriesRefusal::TooManyCells);
    let stopped = SeriesRequest {
        stop: Some(100.0),
        ..request
    };
    fill(&mut book, stopped).unwrap();
    assert_eq!(numbers(&book, "A100:A101"), [Some(100.0), None]);
}

#[test]
fn a_whole_row_of_seeds_with_a_far_stop_is_refused_before_any_line_is_walked() {
    let mut book = Workbook::new_empty().unwrap();
    let seeds = vec![vec!["1".to_string(); usize::from(zenkai_types::MAX_COLS)]];
    book.set_inputs(SHEET, pos("A1"), &seeds).unwrap();
    let row = Range::new(pos("A1"), CellPos::new(pos("A1").row, ColIdx::LAST));
    let request = SeriesRequest {
        range: row,
        series_in: SeriesIn::Columns,
        kind: SeriesType::Linear,
        step: 1.0,
        stop: Some(1000.0),
    };
    let started = Instant::now();
    let planned = book.plan_series(SHEET, request, &AtomicBool::new(false));
    assert!(matches!(
        planned,
        Err(EngineError::Series(SeriesRefusal::TooManyCells))
    ));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_cancelled_plan_stops_with_cancelled() {
    let book = book_with(&[("A1", "1")]);
    let request = down("A1:A10000", SeriesType::Linear, 1.0, None);
    let planned = book.plan_series(SHEET, request, &AtomicBool::new(true));
    assert!(matches!(planned, Err(EngineError::Cancelled)));
}

#[test]
fn a_cancelled_autofill_writes_nothing_and_a_finished_one_reports_progress() {
    let mut book = book_with(&[("A1", "1"), ("A2", "2")]);
    let request = down("A1:A10000", SeriesType::AutoFill, 1.0, None);
    let cancelled = book.fill_series(SHEET, request, &AtomicBool::new(true), &AtomicU64::new(0));
    assert!(matches!(cancelled, Err(EngineError::Cancelled)));
    assert_eq!(inputs(&book, "A3"), [""]);
    book.undo().unwrap();
    assert_eq!(inputs(&book, "A1:A2"), ["1", ""]);
    book.redo().unwrap();
    let progress = AtomicU64::new(0);
    book.fill_series(SHEET, request, &AtomicBool::new(false), &progress)
        .unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), 9_998);
    assert_eq!(numbers(&book, "A10000"), [Some(10_000.0)]);
}

#[test]
fn a_series_past_the_edge_of_the_sheet_is_refused() {
    let mut book = book_with(&[("A1", "1")]);
    let request = down("A1", SeriesType::Linear, 1.0, Some(2_000_000.0));
    assert_eq!(refusal(&mut book, request), SeriesRefusal::PastSheetEdge);
    assert_eq!(inputs(&book, "A2"), [""]);
}

fn opened(build: impl FnOnce(&mut rust_xlsxwriter::Worksheet)) -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("series.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    build(source.add_worksheet());
    source.save(&path).unwrap();
    open_xlsx(&path).unwrap().workbook
}

#[test]
fn merged_cells_ahead_of_the_series_are_refused() {
    let mut book = opened(|sheet| {
        sheet.write_number(0, 0, 1.0).unwrap();
        sheet
            .merge_range(7, 0, 8, 1, "merged", &rust_xlsxwriter::Format::new())
            .unwrap();
    });
    let request = down("A1", SeriesType::Linear, 1.0, Some(40.0));
    assert_eq!(
        refusal(&mut book, request),
        SeriesRefusal::Merged(range("A8:B9"))
    );
    assert_eq!(
        book.fill_blocker(SHEET, range("A1:B9")).unwrap(),
        Some(SeriesRefusal::Merged(range("A8:B9")))
    );
    assert_eq!(book.fill_blocker(SHEET, range("A1:B7")).unwrap(), None);
}

#[test]
fn part_of_an_array_formula_ahead_of_the_series_is_refused() {
    let mut book = opened(|sheet| {
        sheet.write_number(0, 1, 1.0).unwrap();
        sheet.write_array_formula(2, 1, 3, 1, "{=A1:A2*2}").unwrap();
    });
    let request = down("B1", SeriesType::Linear, 1.0, Some(3.0));
    assert_eq!(
        refusal(&mut book, request),
        SeriesRefusal::Array(range("B3:B4"))
    );
    assert_eq!(inputs(&book, "B2"), [""]);
}

// 4000 cells walk without a look at the flag, so only the check of the runs can see it.
fn merge_at_the_end_of_a_4000_cell_series() -> Workbook {
    opened(|sheet| {
        sheet.write_number(0, 0, 1.0).unwrap();
        sheet
            .merge_range(4000, 0, 4001, 1, "merged", &rust_xlsxwriter::Format::new())
            .unwrap();
    })
}

#[test]
fn a_cancel_during_the_check_of_the_runs_writes_nothing() {
    let mut book = merge_at_the_end_of_a_4000_cell_series();
    let request = down("A1", SeriesType::Linear, 1.0, Some(4001.0));
    assert_eq!(
        refusal(&mut book, request),
        SeriesRefusal::Merged(range("A4001:B4002"))
    );
    let depth = book.undo_depth();
    let cancelled = book.fill_series(SHEET, request, &AtomicBool::new(true), &AtomicU64::new(0));
    assert!(matches!(cancelled, Err(EngineError::Cancelled)));
    assert_eq!(inputs(&book, "A2:A3"), ["", ""]);
    assert_eq!(book.undo_depth(), depth);
}

// The one filled cell is walked without a look at the flag, and the one run is past what is
// checked between two.
#[test]
fn a_cancel_during_the_check_of_an_autofill_writes_nothing() {
    let mut book = merge_at_the_end_of_a_4000_cell_series();
    let request = down("A1:A5000", SeriesType::AutoFill, 1.0, None);
    assert_eq!(
        refusal(&mut book, request),
        SeriesRefusal::Merged(range("A4001:B4002"))
    );
    let depth = book.undo_depth();
    let cancelled = book.fill_series(SHEET, request, &AtomicBool::new(true), &AtomicU64::new(0));
    assert!(matches!(cancelled, Err(EngineError::Cancelled)));
    assert_eq!(inputs(&book, "A2:A3"), ["", ""]);
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn only_a_merge_the_series_runs_into_refuses_it() {
    let mut book = opened(|sheet| {
        let format = rust_xlsxwriter::Format::new();
        sheet.write_number(0, 1, 1.0).unwrap();
        sheet.write_number(0, 2, 1.0).unwrap();
        for (top, left, bottom, right) in [(0, 0, 20, 0), (0, 3, 20, 4), (11, 1, 12, 2)] {
            sheet
                .merge_range(top, left, bottom, right, "", &format)
                .unwrap();
        }
    });
    let request = |a1| down(a1, SeriesType::Linear, 1.0, None);
    assert_eq!(
        refusal(&mut book, request("B1:C12")),
        SeriesRefusal::Merged(range("B12:C13"))
    );
    assert_eq!(fill(&mut book, request("B1:C11")).unwrap().cells(), 20);
    assert_eq!(numbers(&book, "C11"), [Some(11.0)]);
}
