// Issue 413: Text to Columns splits one column by delimiters or fixed widths, converts each
// piece by its column's format, writes static values rightwards as one undo step, and
// refuses what Excel refuses before writing anything.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicU32};

use zenkai_engine::{
    Breaks, ColumnFormat, Consecutive, Delimiter, Engine, EngineError, ImportDateOrder, Qualifier,
    Split, SplitDone, SplitPlan, SplitRefusal, TextToColumns, Workbook, YearlessDates,
};
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId, ShownValues, ValueKind};

const SHEET: SheetId = SheetId(0);
const IN_2026: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (at, input) in cells {
        book.set_input(SHEET, pos(at), input).unwrap();
    }
    book
}

fn comma_split() -> Split {
    Split::Delimited {
        delimiters: vec![Delimiter::Comma],
        consecutive: Consecutive::EachSplits,
        qualifier: Qualifier::DoubleQuote,
    }
}

fn job(source: &str, split: Split) -> TextToColumns {
    let mut job = TextToColumns::new(range(source), IN_2026);
    job.split = split;
    job
}

fn plan(book: &Workbook, job: &TextToColumns) -> Result<SplitPlan, EngineError> {
    book.plan_text_to_columns(SHEET, job, &AtomicBool::new(false), &AtomicU32::new(0))
}

fn run(book: &mut Workbook, job: &TextToColumns) -> Result<SplitDone, EngineError> {
    book.text_to_columns(SHEET, job, &AtomicBool::new(false), &AtomicU32::new(0))
}

fn text(book: &Workbook, at: &str) -> String {
    book.cell(SHEET, pos(at)).text
}

fn number(book: &Workbook, at: &str) -> Option<f64> {
    book.cell(SHEET, pos(at)).number
}

fn every_cell(book: &Workbook) -> Vec<String> {
    book.filled_cells(SHEET)
        .into_iter()
        .map(|at| format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

fn refusal(result: Result<SplitPlan, EngineError>) -> SplitRefusal {
    match result {
        Err(EngineError::TextToColumns(refusal)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn semicolon_values_split_into_the_columns_to_the_right() {
    let mut book = book_with(&[("A1", "a;b;c"), ("A2", "d;e")]);
    let split = Split::Delimited {
        delimiters: vec![Delimiter::Semicolon],
        consecutive: Consecutive::EachSplits,
        qualifier: Qualifier::DoubleQuote,
    };
    let done = run(&mut book, &job("A1:A2", split)).unwrap();
    let got: Vec<String> = ["A1", "B1", "C1", "A2", "B2", "C2"]
        .iter()
        .map(|at| text(&book, at))
        .collect();
    assert_eq!(got, ["a", "b", "c", "d", "e", ""]);
    assert_eq!(done.plan.block, range("A1:C2"));
    assert_eq!(done.plan.widest, 3);
    assert_eq!(done.changed, [range("A1:C2")]);
}

#[test]
fn finish_with_the_defaults_turns_numbers_stored_as_text_into_numbers() {
    let mut book = book_with(&[("A1", "'1,234.5"), ("A2", "'007"), ("A3", "'abc")]);
    run(&mut book, &TextToColumns::new(range("A1:A3"), IN_2026)).unwrap();
    assert_eq!(number(&book, "A1"), Some(1234.5));
    assert_eq!(number(&book, "A2"), Some(7.0));
    assert_eq!(book.cell(SHEET, pos("A3")).kind, ValueKind::Text);
    assert_eq!(text(&book, "A3"), "abc");
}

#[test]
fn ids_with_leading_zeros_survive_as_text() {
    let mut book = book_with(&[("A1", "'007,x"), ("A2", "'0042,y")]);
    let mut job = job("A1:A2", comma_split());
    job.formats = vec![ColumnFormat::Text];
    run(&mut book, &job).unwrap();
    for (at, shown) in [("A1", "007"), ("A2", "0042"), ("B1", "x")] {
        assert_eq!(book.cell(SHEET, pos(at)).kind, ValueKind::Text, "{at}");
        assert_eq!(text(&book, at), shown);
    }
}

#[test]
fn fixed_width_records_split_at_their_break_lines() {
    let mut book = book_with(&[("A1", "'007Ann  12.50"), ("A2", "'042Bob   3.00")]);
    let mut job = job("A1:A2", Split::FixedWidth(Breaks::new([3, 8])));
    job.formats = vec![ColumnFormat::Text];
    run(&mut book, &job).unwrap();
    assert_eq!(text(&book, "A1"), "007");
    assert_eq!(text(&book, "B1"), "Ann");
    assert_eq!(number(&book, "C1"), Some(12.5));
    assert_eq!(text(&book, "A2"), "042");
    assert_eq!(text(&book, "B2"), "Bob");
    assert_eq!(number(&book, "C2"), Some(3.0));
}

#[test]
fn dates_are_read_in_the_chosen_order() {
    let mut book = book_with(&[("A1", "'8/10/2026,10/8/2026")]);
    let mut job = job("A1", comma_split());
    job.formats = vec![
        ColumnFormat::Date(ImportDateOrder::Dmy),
        ColumnFormat::Date(ImportDateOrder::Mdy),
    ];
    run(&mut book, &job).unwrap();
    assert_eq!(number(&book, "A1"), Some(46_303.0));
    assert_eq!(number(&book, "B1"), Some(46_303.0));
}

// Only text cells split: a number is deliberately not split by the text its format shows.
#[test]
fn a_number_is_not_split_at_the_grouping_comma_it_shows() {
    let mut book = book_with(&[("A1", "1234.5"), ("A2", "x,y"), ("B1", "kept")]);
    book.set_number_format(SHEET, range("A1"), "#,##0.00")
        .unwrap();
    assert_eq!(text(&book, "A1"), "1,234.50");
    assert_eq!(
        refusal(plan(&book, &job("A1", comma_split()))),
        SplitRefusal::Nothing
    );
    let done = run(&mut book, &job("A1:A2", comma_split())).unwrap();
    assert_eq!(done.plan.not_text, 1);
    assert_eq!(done.changed, [range("A2:B2")]);
    assert_eq!(number(&book, "A1"), Some(1234.5));
    assert_eq!(text(&book, "A1"), "1,234.50");
    assert_eq!(text(&book, "B1"), "kept");
    assert_eq!(text(&book, "B2"), "y");
}

#[test]
fn the_plan_counts_overwritten_cells_and_formulas_over_the_whole_selection() {
    let mut book = book_with(&[
        ("A1", "a,b"),
        ("A2", "=\"c,d\""),
        ("A3", "e"),
        ("B1", "x"),
        ("B3", "z"),
        ("C2", "y"),
    ]);
    let job = job("A1:A3", comma_split());
    let planned = plan(&book, &job).unwrap();
    assert_eq!(planned.overwritten, 2);
    assert_eq!(planned.formulas, 1);
    assert_eq!(planned.rows, 3);
    assert_eq!(planned.widest, 2);
    let done = run(&mut book, &job).unwrap();
    assert_eq!(done.plan, planned);
    assert_eq!(book.input(SHEET, pos("A2")), "c");
    assert_eq!(text(&book, "B2"), "d");
    assert_eq!(text(&book, "B3"), "");
    assert_eq!(text(&book, "C2"), "y");
}

#[test]
fn one_undo_restores_the_sheet_exactly_and_redo_brings_the_split_back() {
    let mut book = book_with(&[
        ("A1", "'007,1,234"),
        ("A2", "=\"x,=y\""),
        ("A3", "5-,TRUE"),
        ("B1", "old"),
        ("C3", "=A1"),
    ]);
    book.set_number_format(SHEET, range("B2"), "@").unwrap();
    let before = every_cell(&book);
    run(&mut book, &job("A1:A3", comma_split())).unwrap();
    let after = every_cell(&book);
    assert_ne!(after, before);
    book.undo().unwrap();
    assert_eq!(every_cell(&book), before);
    book.redo().unwrap();
    assert_eq!(every_cell(&book), after);
}

#[test]
fn a_destination_elsewhere_leaves_the_source_untouched() {
    let mut book = book_with(&[("A1", "a,1"), ("A2", "=\"b,2\""), ("D2", "w")]);
    let source = [book.input(SHEET, pos("A1")), book.input(SHEET, pos("A2"))];
    let mut job = job("A1:A2", comma_split());
    job.destination = pos("D1");
    let done = run(&mut book, &job).unwrap();
    assert_eq!(done.plan.formulas, 0);
    assert_eq!(done.plan.overwritten, 1);
    assert_eq!(
        [book.input(SHEET, pos("A1")), book.input(SHEET, pos("A2"))],
        source
    );
    assert_eq!(text(&book, "D2"), "b");
    assert_eq!(number(&book, "E2"), Some(2.0));
}

#[test]
fn rows_without_source_text_and_cells_past_the_packed_pieces_are_left_alone() {
    let mut book = book_with(&[
        ("A1", "a,b,c"),
        ("A3", "d,e,f"),
        ("B1", "replaced"),
        ("B2", "beside a blank"),
        ("C1", "past the packed pieces"),
    ]);
    let mut job = job("A1:A3", comma_split());
    job.formats = vec![ColumnFormat::General, ColumnFormat::Skip];
    let done = run(&mut book, &job).unwrap();
    assert_eq!(done.plan.overwritten, 1);
    assert_eq!(done.plan.overwrite_first, Some(range("B1")));
    assert_eq!(done.changed, [range("A1:B1"), range("A3:B3")]);
    assert_eq!(text(&book, "A1"), "a");
    assert_eq!(text(&book, "B1"), "c");
    assert_eq!(text(&book, "B2"), "beside a blank");
    assert_eq!(text(&book, "C1"), "past the packed pieces");
    assert_eq!(text(&book, "A3"), "d");
    assert_eq!(text(&book, "B3"), "f");
    assert_eq!(text(&book, "C3"), "");
}

#[test]
fn a_cell_formatted_as_text_keeps_the_piece_as_written() {
    let mut book = book_with(&[("A1", "x,007,=1")]);
    book.set_number_format(SHEET, range("B1:C1"), "@").unwrap();
    run(&mut book, &job("A1", comma_split())).unwrap();
    assert_eq!(book.input(SHEET, pos("B1")), "007");
    assert_eq!(text(&book, "C1"), "=1");
    assert_eq!(book.cell(SHEET, pos("C1")).kind, ValueKind::Text);
}

#[test]
fn a_piece_past_the_formula_limits_is_plain_text_in_a_text_cell() {
    let long = format!("={}", "x".repeat(10_000));
    let mut book = book_with(&[("A1", &format!("'a,{long}")), ("B1", "old")]);
    book.set_number_format(SHEET, range("B1"), "@").unwrap();
    let before = every_cell(&book);
    run(&mut book, &job("A1", comma_split())).unwrap();
    let after = every_cell(&book);
    assert_eq!(text(&book, "B1"), long);
    assert_eq!(book.cell(SHEET, pos("B1")).kind, ValueKind::Text);
    book.undo().unwrap();
    assert_eq!(every_cell(&book), before);
    book.redo().unwrap();
    assert_eq!(every_cell(&book), after);
}

#[test]
fn a_refusal_in_a_later_rectangle_leaves_every_rectangle_and_the_history_alone() {
    let mut book = book_with(&[("A1", "x,y"), ("A3", "v,w"), ("B1", "old")]);
    book.set_input(SHEET, pos("B3"), "=SEQUENCE(2)").unwrap();
    book.set_input(SHEET, pos("E9"), "undone").unwrap();
    book.set_input(SHEET, pos("E9"), "redone").unwrap();
    book.undo().unwrap();
    let before = every_cell(&book);
    assert!(matches!(
        run(&mut book, &job("A1:A3", comma_split())),
        Err(EngineError::TextToColumns(SplitRefusal::Array(_)))
    ));
    assert_eq!(every_cell(&book), before);
    book.redo().unwrap();
    assert_eq!(text(&book, "E9"), "redone");
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(text(&book, "E9"), "");
    assert_eq!(text(&book, "B1"), "old");
}

#[test]
fn alternating_rows_are_one_undo_step_and_leave_the_rows_between_alone() {
    let mut book = Workbook::new_empty().unwrap();
    for row in 0..40 {
        let written = if row % 2 == 0 { "p,q" } else { "7" };
        let at = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0));
        book.set_input(SHEET, at, written).unwrap();
    }
    let before = every_cell(&book);
    let done = run(&mut book, &job("A1:A40", comma_split())).unwrap();
    assert_eq!(done.changed.len(), 20);
    assert_eq!(text(&book, "B39"), "q");
    assert_eq!(text(&book, "B40"), "");
    assert_eq!(number(&book, "A40"), Some(7.0));
    book.undo().unwrap();
    assert_eq!(every_cell(&book), before);
}

#[test]
fn a_whole_column_is_clipped_to_the_used_range_and_progress_reaches_its_end() {
    let book = book_with(&[("A1", "a,b"), ("A3", "c"), ("C5", "far")]);
    let rows_read = AtomicU32::new(0);
    let planned = book
        .plan_text_to_columns(
            SHEET,
            &job("A1:A1048576", comma_split()),
            &AtomicBool::new(false),
            &rows_read,
        )
        .unwrap();
    assert_eq!(planned.source, range("A1:A5"));
    assert_eq!(planned.rows, 2);
    assert_eq!(rows_read.into_inner(), 5);
}

#[test]
fn a_cancel_stops_before_anything_is_written() {
    let mut book = book_with(&[("A1", "a,b"), ("B1", "kept")]);
    let before = every_cell(&book);
    let job = job("A1", comma_split());
    let cancel = AtomicBool::new(true);
    let planned = book.plan_text_to_columns(SHEET, &job, &cancel, &AtomicU32::new(0));
    assert!(matches!(planned, Err(EngineError::Cancelled)));
    let ran = book.text_to_columns(SHEET, &job, &cancel, &AtomicU32::new(0));
    assert!(matches!(ran, Err(EngineError::Cancelled)));
    assert_eq!(every_cell(&book), before);
}

#[test]
fn what_excel_refuses_is_refused_before_anything_is_written() {
    let mut book = book_with(&[("A1", "a,b"), ("A2", "c"), ("A3", "d")]);
    let before = every_cell(&book);
    assert_eq!(
        refusal(plan(&book, &job("A1:B3", comma_split()))),
        SplitRefusal::SeveralColumns
    );
    assert_eq!(
        refusal(plan(&book, &job("D1:D9", comma_split()))),
        SplitRefusal::Nothing
    );
    let cases = [
        ("A2", SplitRefusal::Overlap),
        ("XFD1", SplitRefusal::PastLastColumn),
        ("D1048576", SplitRefusal::PastLastRow),
    ];
    for (destination, refused) in cases {
        let mut job = job("A1:A3", comma_split());
        job.destination = pos(destination);
        assert_eq!(refusal(plan(&book, &job)), refused, "{destination}");
        assert!(run(&mut book, &job).is_err());
    }
    let mut skipped = job("A1:A3", comma_split());
    skipped.formats = vec![ColumnFormat::Skip, ColumnFormat::Skip];
    assert_eq!(refusal(plan(&book, &skipped)), SplitRefusal::EverySkipped);
    let wide = book_with(&[("A1", &",".repeat(16_384))]);
    assert_eq!(
        refusal(plan(&wide, &job("A1", comma_split()))),
        SplitRefusal::PastLastColumn
    );
    assert_eq!(every_cell(&book), before);
}

#[test]
fn a_destination_beside_the_source_is_valid_and_only_written_cells_can_overlap() {
    let mut book = book_with(&[("A1", "a,b"), ("A5", "c,d"), ("E1", "x,y")]);
    let mut beside = job("A1:A5", comma_split());
    beside.destination = book.text_to_columns_destination(SHEET, "$B$1").unwrap();
    let done = run(&mut book, &beside).unwrap();
    assert_eq!(done.plan.block, range("B1:C5"));
    assert_eq!(book.input(SHEET, pos("A1")), "a,b");
    assert_eq!(text(&book, "C5"), "d");
    let mut skipping_the_source = job("E1", comma_split());
    skipping_the_source.destination = pos("D1");
    skipping_the_source.formats = vec![ColumnFormat::General, ColumnFormat::Skip];
    let done = run(&mut book, &skipping_the_source).unwrap();
    assert_eq!(done.changed, [range("D1")]);
    assert_eq!(text(&book, "D1"), "x");
    assert_eq!(book.input(SHEET, pos("E1")), "x,y");
    let mut onto_the_source = job("E1", comma_split());
    onto_the_source.destination = pos("D1");
    assert_eq!(
        refusal(plan(&book, &onto_the_source)),
        SplitRefusal::Overlap
    );
}

#[test]
fn an_array_in_the_written_cells_is_refused_whole() {
    let mut book = book_with(&[("A2", "a,b"), ("B1", "=SEQUENCE(2)")]);
    let before = every_cell(&book);
    let refused = refusal(plan(&book, &job("A2", comma_split())));
    assert!(
        matches!(refused, SplitRefusal::Array(array) if array.contains(pos("B1")) && array.contains(pos("B2"))),
        "{refused:?}"
    );
    assert!(run(&mut book, &job("A2", comma_split())).is_err());
    assert_eq!(every_cell(&book), before);
    let mut skipped = job("A2", comma_split());
    skipped.formats = vec![ColumnFormat::General, ColumnFormat::Skip];
    assert!(plan(&book, &skipped).is_ok());
}

#[test]
fn an_array_formula_that_gives_one_value_is_overwritten_and_undone() {
    let formula = "=SUM(ABS(D1:D2))";
    let mut book = book_with(&[("A2", "a,b"), ("B2", formula), ("D1", "-4"), ("D2", "5")]);
    assert_eq!(text(&book, "B2"), "9");
    run(&mut book, &job("A2", comma_split())).unwrap();
    assert_eq!(text(&book, "B2"), "b");
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("B2")), formula);
    assert_eq!(text(&book, "B2"), "9");
}

#[test]
fn merged_cells_in_the_way_are_refused() {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "a,b").unwrap();
    sheet
        .merge_range(0, 1, 0, 2, "merged", &rust_xlsxwriter::Format::new())
        .unwrap();
    let book = Workbook::from_xlsx_bytes(&source.save_to_buffer().unwrap(), "m").unwrap();
    assert_eq!(
        refusal(plan(&book, &job("A1", comma_split()))),
        SplitRefusal::Merged(range("B1:C1"))
    );
}

#[test]
fn rows_a_filter_hides_are_refused() {
    let mut book = book_with(&[("A1", "head"), ("A2", "x,1"), ("A3", "y,2")]);
    book.toggle_auto_filter(SHEET, range("A1:A3")).unwrap();
    book.set_column_filter(
        SHEET,
        pos("A1").col,
        Some(ShownValues {
            values: vec!["x,1".to_string()],
            blanks: false,
        }),
    )
    .unwrap();
    assert_eq!(
        refusal(plan(&book, &job("A1:A3", comma_split()))),
        SplitRefusal::Filtered
    );
}

#[test]
fn the_destination_is_a_cell_on_the_same_sheet() {
    let mut book = book_with(&[("A1", "a")]);
    let other = book.add_sheet().unwrap();
    let names: Vec<String> = book.sheets().into_iter().map(|info| info.name).collect();
    let here = &names[0];
    let there = book
        .sheets()
        .into_iter()
        .find(|info| info.id == other)
        .unwrap()
        .name;
    let qualified = format!("{here}!E5");
    for (typed, at) in [
        ("C1", "C1"),
        ("$C$2", "C2"),
        ("c3:d9", "C3"),
        ("D:D", "D1"),
        (qualified.as_str(), "E5"),
    ] {
        assert_eq!(
            book.text_to_columns_destination(SHEET, typed),
            Ok(pos(at)),
            "{typed}"
        );
    }
    assert_eq!(
        book.text_to_columns_destination(SHEET, &format!("{there}!C1")),
        Err(SplitRefusal::OtherSheet)
    );
    for typed in ["", "not a ref!", "Nowhere!A1", "A0", "XFE1", "Total"] {
        assert_eq!(
            book.text_to_columns_destination(SHEET, typed),
            Err(SplitRefusal::InvalidDestination),
            "{typed}"
        );
    }
}

#[test]
fn the_finish_scan_counts_every_general_loss_separately() {
    let book = book_with(&[
        ("A1", "'007"),
        ("A2", "'12345678901234567890"),
        ("A3", "'1.10"),
        ("A4", "'1E5"),
        ("A5", "'1-2-2026"),
        ("A6", "'abc"),
        ("A7", "'1-2"),
        ("A8", "'MAR1"),
        ("A9", "'Apt 4"),
        ("A10", "'Main St 12"),
        ("A11", "'-1-2"),
        ("A12", "'@1-2"),
    ]);
    let planned = plan(&book, &job("A1:A12", comma_split())).unwrap();
    assert_eq!(planned.general_zeros, 1);
    assert_eq!(planned.general_digits, 1);
    assert_eq!(planned.general_changed, 2);
    assert_eq!(planned.general_dates, 3);
    assert_eq!(planned.date_unparsed, 0);
}

#[test]
fn padded_fixed_width_pieces_are_counted_as_they_are_written() {
    let mut book = book_with(&[
        ("A1", "'  2026-01-02  x"),
        ("A2", "'      007     x"),
        ("A3", "'  1234567890123456789 x"),
        ("A4", "'  1.10        x"),
        ("A5", "'  13/45/2026  x"),
    ]);
    let fixed = |source: &str, at: u32| job(source, Split::FixedWidth(Breaks::new([at])));
    let dates = fixed("A1", 14);
    assert_eq!(plan(&book, &dates).unwrap().general_dates, 1);
    run(&mut book, &dates).unwrap();
    assert_eq!(number(&book, "A1"), Some(46_024.0));
    assert_eq!(plan(&book, &fixed("A2", 14)).unwrap().general_zeros, 1);
    assert_eq!(plan(&book, &fixed("A3", 22)).unwrap().general_digits, 1);
    assert_eq!(plan(&book, &fixed("A4", 14)).unwrap().general_changed, 1);
    let mut unparsed = fixed("A5", 14);
    unparsed.formats = vec![ColumnFormat::Date(ImportDateOrder::Mdy)];
    assert_eq!(plan(&book, &unparsed).unwrap().date_unparsed, 1);
}

// Like typing it, a delimited piece with spaces around a date is not read as one: the
// engine reads dates untrimmed, so it is written as text and not counted.
#[test]
fn a_date_with_spaces_around_it_stays_text_and_is_not_counted() {
    let mut book = book_with(&[("A1", "' 1/2/2026,1/2/2026 ,1/2/2026")]);
    assert_eq!(
        plan(&book, &job("A1", comma_split()))
            .unwrap()
            .general_dates,
        1
    );
    run(&mut book, &job("A1", comma_split())).unwrap();
    for (at, shown) in [("A1", " 1/2/2026"), ("B1", "1/2/2026 ")] {
        assert_eq!(book.cell(SHEET, pos(at)).kind, ValueKind::Text, "{at}");
        assert_eq!(text(&book, at), shown, "{at}");
    }
    assert_eq!(number(&book, "C1"), Some(46_024.0));
}

#[test]
fn general_writes_dates_logicals_and_errors_as_values_and_the_rest_as_text() {
    let source = "'10/8/2026,2/29/1900,TRUE,false,#N/A,1:30,1-2,MAR1,Apt 4,-1-2,@1-2";
    let mut book = book_with(&[("A1", source)]);
    let planned = plan(&book, &job("A1", comma_split())).unwrap();
    assert_eq!(planned.general_dates, 4);
    run(&mut book, &job("A1", comma_split())).unwrap();
    assert_eq!(number(&book, "A1"), Some(46_303.0));
    assert_eq!(number(&book, "B1"), Some(60.0));
    assert_day_month(&book, "G1", "2026-01-02");
    assert_day_month(&book, "H1", "2026-03-01");
    for (at, shown, kind) in [
        ("C1", "TRUE", ValueKind::Bool),
        ("D1", "FALSE", ValueKind::Bool),
        ("E1", "#N/A", ValueKind::Error),
        ("F1", "1:30", ValueKind::Text),
        ("I1", "Apt 4", ValueKind::Text),
        ("J1", "-1-2", ValueKind::Text),
        ("K1", "@1-2", ValueKind::Text),
    ] {
        assert_eq!(book.cell(SHEET, pos(at)).kind, kind, "{at}");
        assert_eq!(text(&book, at), shown, "{at}");
    }
}

#[test]
fn pieces_that_look_like_formulas_are_text_and_never_computed() {
    let mut book = book_with(&[("A1", "'=1+1,+2+3,-4+x,@SUM(1),=1+1")]);
    book.set_number_format(SHEET, range("E1"), "@").unwrap();
    run(&mut book, &job("A1", comma_split())).unwrap();
    for (at, shown) in [
        ("A1", "=1+1"),
        ("B1", "+2+3"),
        ("C1", "-4+x"),
        ("D1", "@SUM(1)"),
        ("E1", "=1+1"),
    ] {
        assert_eq!(book.cell(SHEET, pos(at)).kind, ValueKind::Text, "{at}");
        assert_eq!(text(&book, at), shown, "{at}");
    }
}

#[test]
fn a_text_cell_keeps_dates_logicals_and_numbers_as_written() {
    let mut book = book_with(&[("A1", "x,10/8/2026,TRUE,#N/A,1.50")]);
    book.set_number_format(SHEET, range("B1:E1"), "@").unwrap();
    run(&mut book, &job("A1", comma_split())).unwrap();
    for (at, shown) in [
        ("B1", "10/8/2026"),
        ("C1", "TRUE"),
        ("D1", "#N/A"),
        ("E1", "1.50"),
    ] {
        assert_eq!(book.cell(SHEET, pos(at)).kind, ValueKind::Text, "{at}");
        assert_eq!(text(&book, at), shown, "{at}");
    }
}

#[test]
fn date_pieces_that_do_not_fit_their_order_are_counted_and_stay_text() {
    let mut book = book_with(&[("A1", "'13/45/2026")]);
    let mut job = job("A1", comma_split());
    job.formats = vec![ColumnFormat::Date(ImportDateOrder::Mdy)];
    let planned = plan(&book, &job).unwrap();
    assert_eq!(planned.date_unparsed, 1);
    assert_eq!(planned.general_zeros, 0);
    run(&mut book, &job).unwrap();
    assert_eq!(text(&book, "A1"), "13/45/2026");
}

#[test]
fn only_text_cells_split_and_blanks_are_never_counted() {
    let mut book = book_with(&[
        ("A1", "'a,b"),
        ("A2", "42"),
        ("A3", "TRUE"),
        ("A4", "=1/0"),
        ("A6", "'c,d"),
    ]);
    let planned = plan(&book, &job("A1:A6", comma_split())).unwrap();
    assert_eq!(planned.rows, 2);
    assert_eq!(planned.not_text, 3);
    let done = run(&mut book, &job("A1:A6", comma_split())).unwrap();
    assert_eq!(done.plan.not_text, 3);
    assert_eq!(text(&book, "A2"), "42");
    assert_eq!(text(&book, "B1"), "b");
    assert_eq!(text(&book, "B6"), "d");
}

#[test]
fn a_filter_hiding_rows_is_found_before_the_wizard_opens() {
    let mut book = book_with(&[("A1", "a;b"), ("A2", "c;d")]);
    book.toggle_auto_filter(SHEET, range("A1:A2")).unwrap();
    assert!(!book.text_to_columns_filtered(SHEET, range("A1")).unwrap());
    book.set_column_filter(
        SHEET,
        pos("A1").col,
        Some(ShownValues {
            values: vec!["a;b".to_string()],
            blanks: true,
        }),
    )
    .unwrap();
    assert!(
        book.text_to_columns_filtered(SHEET, range("A1:A2"))
            .unwrap()
    );
}

#[test]
fn the_preview_reads_only_the_first_rows_in_order() {
    let mut book = Workbook::new_empty().unwrap();
    for row in (0..300).rev() {
        if row != 1 {
            let at = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0));
            book.set_input(SHEET, at, &format!("r{row}")).unwrap();
        }
    }
    let shown = |source: &str, max_rows| -> Vec<String> {
        book.text_to_columns_preview(SHEET, &job(source, comma_split()), max_rows)
            .unwrap()
            .into_iter()
            .map(|row| row.text)
            .collect()
    };
    assert_eq!(shown("A1:A300", 4), ["r0", "r2", "r3"]);
    assert_eq!(shown("A1:A1048576", 100).len(), 99);
    assert_eq!(shown("A299:A300", 100), ["r298", "r299"]);
    assert!(shown("A1:A300", 0).is_empty());
}

#[test]
fn the_preview_marks_cells_that_are_left_as_they_are() {
    let book = book_with(&[("A1", "'a;b"), ("A2", "42"), ("A3", "'c"), ("A5", "'d;e;f")]);
    let split = Split::Delimited {
        delimiters: vec![Delimiter::Semicolon],
        consecutive: Consecutive::EachSplits,
        qualifier: Qualifier::DoubleQuote,
    };
    let preview = book
        .text_to_columns_preview(SHEET, &job("A1:A5", split), 100)
        .unwrap();
    assert_eq!(preview.len(), 4);
    assert_eq!(preview[0].pieces, ["a", "b"]);
    assert!(preview[0].is_text);
    assert!(!preview[1].is_text);
    assert!(preview[1].pieces.is_empty());
    assert_eq!(preview[2].pieces, ["c"]);
    assert_eq!(preview[3].pieces, ["d", "e", "f"]);
    let capped = book
        .text_to_columns_preview(SHEET, &job("A1:A5", Split::default()), 2)
        .unwrap();
    assert_eq!(capped.len(), 2);
}

fn serial(iso: &str) -> f64 {
    let control = book_with(&[("A1", iso)]);
    number(&control, "A1").unwrap()
}

fn assert_day_month(book: &Workbook, at: &str, iso: &str) {
    let cell = book.cell(SHEET, pos(at));
    assert_eq!(cell.number, Some(serial(iso)), "{at}");
    assert_eq!(cell.style.num_fmt, "d-mmm", "{at}");
}

// Issue 441: Excel's General reads a day and month without a year as that day of the
// current year, in the locale's order, and the Finish scan counts each one.
#[test]
fn general_reads_a_day_and_month_as_a_date_of_the_current_year() {
    let mut book = book_with(&[("A1", "'1-2,MAR1,A1-2"), ("A2", "'2-Mar,13-13,1/2")]);
    let job = job("A1:A2", comma_split());
    assert_eq!(plan(&book, &job).unwrap().general_dates, 4);
    run(&mut book, &job).unwrap();
    for (at, iso) in [
        ("A1", "2026-01-02"),
        ("B1", "2026-03-01"),
        ("A2", "2026-03-02"),
        ("C2", "2026-01-02"),
    ] {
        assert_day_month(&book, at, iso);
    }
    assert_eq!(text(&book, "A1"), "2-Jan");
    for (at, kept) in [("C1", "A1-2"), ("B2", "13-13")] {
        assert_eq!(book.cell(SHEET, pos(at)).kind, ValueKind::Text, "{at}");
        assert_eq!(text(&book, at), kept);
    }
}

#[test]
fn spanish_general_reads_the_day_first() {
    let mut book = book_with(&[("A1", "'1-2,ENE5,1.2")]);
    let mut job = job("A1", comma_split());
    job.dates = YearlessDates {
        language: Language::Spanish,
        this_year: 2026,
    };
    assert_eq!(plan(&book, &job).unwrap().general_dates, 2);
    run(&mut book, &job).unwrap();
    assert_day_month(&book, "A1", "2026-02-01");
    assert_day_month(&book, "B1", "2026-01-05");
    assert_eq!(number(&book, "C1"), Some(1.2));
}

#[test]
fn a_day_and_month_keeps_a_text_or_date_format_of_its_target() {
    let mut book = book_with(&[("A1", "'x,1-2,1-2")]);
    book.set_number_format(SHEET, range("B1"), "@").unwrap();
    book.set_number_format(SHEET, range("C1"), "dd/mm/yyyy")
        .unwrap();
    run(&mut book, &job("A1", comma_split())).unwrap();
    assert_eq!(book.cell(SHEET, pos("B1")).kind, ValueKind::Text);
    assert_eq!(text(&book, "B1"), "1-2");
    assert_eq!(number(&book, "C1"), Some(serial("2026-01-02")));
    assert_eq!(text(&book, "C1"), "02/01/2026");
}

#[test]
fn one_undo_takes_back_the_dates_and_their_format() {
    let mut book = book_with(&[("A1", "'1-2,MAR1"), ("A2", "'3/4,x"), ("B2", "old")]);
    let before = every_cell(&book);
    run(&mut book, &job("A1:A2", comma_split())).unwrap();
    let after = every_cell(&book);
    assert_day_month(&book, "A2", "2026-03-04");
    book.undo().unwrap();
    assert_eq!(every_cell(&book), before);
    book.redo().unwrap();
    assert_eq!(every_cell(&book), after);
}

#[test]
fn a_day_and_month_into_another_number_format_is_written_as_typed() {
    let formats = [("B1", "# ?/?"), ("C1", "0.00")];
    let mut book = book_with(&[("A1", "'x,1/2,1-2")]);
    let mut keyed = Workbook::new_empty().unwrap();
    for (at, code) in formats {
        book.set_number_format(SHEET, range(at), code).unwrap();
        keyed.set_number_format(SHEET, range(at), code).unwrap();
    }
    keyed.set_input(SHEET, pos("B1"), "1/2").unwrap();
    keyed.set_input(SHEET, pos("C1"), "1-2").unwrap();
    run(&mut book, &job("A1", comma_split())).unwrap();
    for (at, code) in formats {
        assert_eq!(
            book.cell(SHEET, pos(at)),
            keyed.cell(SHEET, pos(at)),
            "{at}"
        );
        assert_eq!(book.cell(SHEET, pos(at)).style.num_fmt, code, "{at}");
    }
}
