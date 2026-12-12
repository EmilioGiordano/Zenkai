// Issue 413: whatever the column, split and options, with merges, arrays and filters in the
// way, Text to Columns either refuses and changes nothing, or changes only the cells it
// reports, never a merged, array or hidden cell nor the source unless in place, counts the
// cells it overwrites, and one undo gives the sheet back exactly. The Text format keeps any
// string as written.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32};

use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestRng, TestRunner};
use zenkai_engine::{
    Breaks, ColumnFormat, Consecutive, Delimiter, Engine, EngineError, ImportDateOrder, Qualifier,
    Split, SplitRefusal, TextToColumns, Workbook, YearlessDates,
};
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId, ShownValues, ValueKind};

const SHEET: SheetId = SheetId(0);
const IN_2026: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};
const ROWS: i64 = 6;
const COLS: i64 = 6;

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn source_text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        // Never a leading minus, which the engine reads as a formula.
        "[a-c0-9 ,;\"'.][a-c0-9 ,;\"'.-]{0,9}",
        (-50i32..50).prop_map(|n| n.to_string()),
        Just("=\"x,y\"".to_string()),
        Just("=B1&\",1\"".to_string()),
        Just("'007,1,234".to_string()),
        Just("'8/10/2026,5-,TRUE".to_string()),
    ]
}

fn neighbour() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z]{1,3}",
        (-9i32..10).prop_map(|n| n.to_string()),
        Just("=A1".to_string()),
        Just("=SUM(A1:F6)".to_string()),
    ]
}

fn split() -> impl Strategy<Value = Split> {
    let delimiter = prop::sample::select(vec![
        Delimiter::Comma,
        Delimiter::Semicolon,
        Delimiter::Space,
        Delimiter::Other('.'),
    ]);
    prop_oneof![
        (
            prop::collection::vec(delimiter, 0..3),
            any::<bool>(),
            prop::sample::select(vec![
                Qualifier::DoubleQuote,
                Qualifier::SingleQuote,
                Qualifier::None
            ]),
        )
            .prop_map(|(delimiters, as_one, qualifier)| Split::Delimited {
                delimiters,
                consecutive: if as_one {
                    Consecutive::TreatedAsOne
                } else {
                    Consecutive::EachSplits
                },
                qualifier,
            }),
        prop::collection::vec(0u32..8, 0..4).prop_map(|at| Split::FixedWidth(Breaks::new(at))),
    ]
}

fn format() -> impl Strategy<Value = ColumnFormat> {
    prop_oneof![
        3 => Just(ColumnFormat::General),
        2 => Just(ColumnFormat::Text),
        1 => Just(ColumnFormat::Skip),
        1 => prop::sample::select(vec![ImportDateOrder::Dmy, ImportDateOrder::Mdy, ImportDateOrder::Ymd])
            .prop_map(ColumnFormat::Date),
    ]
}

fn inputs(book: &Workbook) -> Vec<(CellPos, String)> {
    book.filled_cells(SHEET)
        .into_iter()
        .map(|at| (at, book.input(SHEET, at)))
        .collect()
}

fn every_cell(book: &Workbook) -> Vec<String> {
    book.filled_cells(SHEET)
        .into_iter()
        .map(|at| format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

#[derive(Clone, Debug)]
struct Sheet {
    column: Vec<String>,
    beside: Vec<(i64, i64, String)>,
    text_formatted: Option<i64>,
    // First row and column, then the rows and columns past them.
    merge: Option<(i64, i64, i64, i64)>,
    array: Option<(i64, i64)>,
    filtered: bool,
}

fn sheet() -> impl Strategy<Value = Sheet> {
    (
        prop::collection::vec(source_text(), ROWS as usize),
        prop::collection::vec((0..ROWS + 2, 1..COLS, neighbour()), 0..8),
        prop::option::of(1..COLS),
        prop::option::weighted(0.3, (0..ROWS + 2, 0..COLS, 0..2i64, 1..3i64)),
        prop::option::weighted(0.3, (0..ROWS + 1, 0..COLS)),
        prop::bool::weighted(0.25),
    )
        .prop_map(
            |(column, beside, text_formatted, merge, array, filtered)| Sheet {
                column,
                beside,
                text_formatted,
                merge,
                array,
                filtered,
            },
        )
}

fn merged_range((row, col, down, right): (i64, i64, i64, i64)) -> Range {
    Range::new(pos(row, col), pos(row + down, col + right))
}

// What the sheet ends up holding: the cells of its array, and the rows its filter hides.
struct Built {
    book: Workbook,
    array_cells: Vec<CellPos>,
    hidden: Vec<i64>,
}

// The merge comes from a file, since only a file makes one; every other cell is typed.
fn build(sheet: &Sheet) -> Built {
    let mut file = rust_xlsxwriter::Workbook::new();
    let first = file.add_worksheet();
    if let Some(merge) = sheet.merge {
        let range = merged_range(merge);
        first
            .merge_range(
                range.start.row.get(),
                range.start.col.get(),
                range.end.row.get(),
                range.end.col.get(),
                "",
                &rust_xlsxwriter::Format::new(),
            )
            .unwrap();
    }
    let mut book = Workbook::from_xlsx_bytes(&file.save_to_buffer().unwrap(), "p").unwrap();
    let merged: Vec<Range> = sheet.merge.map(merged_range).into_iter().collect();
    let free = |at: CellPos| !merged.iter().any(|range| range.contains(at));
    if let Some(col) = sheet.text_formatted {
        let whole = Range::new(pos(0, col), pos(ROWS + 2, col));
        book.set_number_format(SHEET, whole, "@").unwrap();
    }
    for (row, text) in (0..).zip(&sheet.column) {
        if free(pos(row, 0)) {
            book.set_input(SHEET, pos(row, 0), text).unwrap();
        }
    }
    for (row, col, text) in &sheet.beside {
        if free(pos(*row, *col)) {
            book.set_input(SHEET, pos(*row, *col), text).unwrap();
        }
    }
    let mut array_cells = Vec::new();
    if let Some((row, col)) = sheet.array
        && free(pos(row, col))
    {
        book.set_input(SHEET, pos(row, col), "=SEQUENCE(2)")
            .unwrap();
        // In a column formatted as Text the formula is kept as text, not as an array.
        if book.cell(SHEET, pos(row, col)).kind == ValueKind::Number {
            array_cells.push(pos(row, col));
            let below = pos(row + 1, col);
            let spilled = book.input(SHEET, below).is_empty()
                && book.cell(SHEET, below).kind != ValueKind::Empty;
            if spilled {
                array_cells.push(below);
            }
        }
    }
    let mut hidden = Vec::new();
    let column_a = Range::new(pos(0, 0), pos(ROWS - 1, 0));
    if sheet.filtered && book.toggle_auto_filter(SHEET, column_a).is_ok() {
        let shown = book.cell(SHEET, pos(1, 0)).text;
        let filter = ShownValues {
            values: vec![shown.clone()],
            blanks: shown.is_empty(),
        };
        if book
            .set_column_filter(SHEET, ColIdx::clamped(0), Some(filter))
            .is_ok()
        {
            hidden = (1..ROWS)
                .filter(|row| book.cell(SHEET, pos(*row, 0)).text != shown)
                .collect();
        }
    }
    Built {
        book,
        array_cells,
        hidden,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Path {
    InPlace,
    Elsewhere,
    Overlap,
    Merged,
    Array,
    Filtered,
    OtherRefusal,
}

fn path_of(error: &EngineError) -> Path {
    match error {
        EngineError::TextToColumns(SplitRefusal::Overlap) => Path::Overlap,
        EngineError::TextToColumns(SplitRefusal::Merged(_)) => Path::Merged,
        EngineError::TextToColumns(SplitRefusal::Array(_)) => Path::Array,
        EngineError::TextToColumns(SplitRefusal::Filtered) => Path::Filtered,
        _ => Path::OtherRefusal,
    }
}

fn check_split(
    sheet: &Sheet,
    split: Split,
    formats: Vec<ColumnFormat>,
    destination: Option<(i64, i64)>,
) -> Result<Path, TestCaseError> {
    let Built {
        mut book,
        array_cells,
        hidden,
    } = build(sheet);
    let before = every_cell(&book);
    let before_inputs = inputs(&book);
    let source = Range::new(pos(0, 0), pos(ROWS - 1, 0));
    let mut job = TextToColumns::new(source, IN_2026);
    job.split = split;
    job.formats = formats;
    if let Some((row, col)) = destination {
        job.destination = pos(row, col);
    }
    let (cancel, rows_read) = (AtomicBool::new(false), AtomicU32::new(0));
    let planned = book
        .plan_text_to_columns(SHEET, &job, &cancel, &rows_read)
        .ok();
    let done = match book.text_to_columns(SHEET, &job, &cancel, &rows_read) {
        Err(error) => {
            prop_assert!(planned.is_none());
            prop_assert_eq!(every_cell(&book), before);
            return Ok(path_of(&error));
        }
        Ok(done) => done,
    };
    prop_assert_eq!(planned, Some(done.plan));
    let in_place = job.destination == source.start;
    let changed = |at: &CellPos| done.changed.iter().any(|range| range.contains(*at));
    for range in &done.changed {
        prop_assert!(
            in_place || !range.intersects(&source),
            "{} overlaps the source",
            range
        );
        if let Some(merge) = sheet.merge {
            prop_assert!(
                !range.intersects(&merged_range(merge)),
                "{} is merged",
                range
            );
        }
    }
    prop_assert!(!array_cells.iter().any(changed), "an array was written");
    prop_assert!(hidden.is_empty(), "the source has rows a filter hides");
    let after_inputs = inputs(&book);
    let outside = |cells: &[(CellPos, String)]| -> Vec<(CellPos, String)> {
        cells
            .iter()
            .filter(|(at, _)| !changed(at))
            .cloned()
            .collect()
    };
    prop_assert_eq!(outside(&after_inputs), outside(&before_inputs));
    let overwritten = before_inputs
        .iter()
        .filter(|(at, _)| changed(at) && !done.plan.source.contains(*at))
        .count() as u64;
    prop_assert_eq!(done.plan.overwritten, overwritten);
    let after = every_cell(&book);
    book.undo().unwrap();
    prop_assert_eq!(every_cell(&book), before);
    book.redo().unwrap();
    prop_assert_eq!(every_cell(&book), after);
    Ok(if in_place {
        Path::InPlace
    } else {
        Path::Elsewhere
    })
}

#[test]
fn a_split_changes_only_what_it_reports_and_one_undo_gives_the_sheet_back() {
    let config = Config {
        cases: 512,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let paths = RefCell::new(BTreeMap::<Path, u32>::new());
    let cases = (
        sheet(),
        split(),
        prop::collection::vec(format(), 0..4),
        // In place, anywhere, or inside the source column, which must overlap.
        prop_oneof![
            Just(None),
            (0..ROWS + 2, 0..COLS + 2).prop_map(Some),
            (1..ROWS).prop_map(|row| Some((row, 0))),
        ],
    );
    let result = runner.run(&cases, |(sheet, split, formats, destination)| {
        let path = check_split(&sheet, split, formats, destination)?;
        *paths.borrow_mut().entry(path).or_default() += 1;
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    let paths = paths.into_inner();
    eprintln!("text to columns paths: {paths:?}");
    let count = |path| paths.get(&path).copied().unwrap_or(0);
    // Every refusal must be under test, not only the paths random sheets reach easily.
    for (path, floor) in [
        (Path::InPlace, 40),
        (Path::Elsewhere, 40),
        (Path::Overlap, 20),
        (Path::Merged, 10),
        (Path::Array, 10),
        (Path::Filtered, 20),
    ] {
        assert!(
            count(path) >= floor,
            "only {} cases took {path:?}",
            count(path)
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn general_counts_the_dates_the_engine_writes(
        written in (" {0,2}", prop_oneof![
            "[0-9]{1,4}[-/.][0-9]{1,4}[-/.][0-9]{1,4}",
            "(1[0-2]|[1-9])[-/](3[01]|[12][0-9]|[1-9])[-/](19|20)?[0-9]{2}",
            "(19|20)[0-9]{2}[-/.][0-9]{1,2}[-/.][0-9]{1,2}",
            "(Jan|Feb|Mar|May|Sep|June|December|jan|MAR)[-/][0-9]{1,2}[-/][0-9]{2,4}",
            "[0-9]{1,2}/[0-9]{1,2}/[-+]?[0-9]{1,3}",
            "[0-9]{1,2}-[0-9]{1,2}",
            "[A-Z][a-z]{2} [0-9]{1,2}",
            "(ENE|abr|Dic|Mar|may|June|Sep|marzo)[-/ ]?[0-9]{1,3}",
            "[0-9]{1,3}[-/ ](ene|Mar|DIC|Apr|agosto)",
        ], " {0,2}")
            .prop_map(|(before, date, after)| format!("{before}{date}{after}")),
        spanish in any::<bool>(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        let source = pos(0, 0);
        book.set_input(SHEET, source, &format!("'{written}")).unwrap();
        let language = if spanish { Language::Spanish } else { Language::English };
        let dates = YearlessDates { language, ..IN_2026 };
        let job = TextToColumns::new(Range::single(source), dates);
        let (cancel, rows_read) = (AtomicBool::new(false), AtomicU32::new(0));
        let done = book.text_to_columns(SHEET, &job, &cancel, &rows_read).unwrap();
        let is_date = book.cell(SHEET, source).kind == ValueKind::Number;
        prop_assert_eq!(done.plan.general_dates, u64::from(is_date), "{}", written);
    }

    #[test]
    fn the_text_format_keeps_any_string_exactly(
        written in any::<String>().prop_filter("a cell with text", |text| !text.is_empty()),
        into_text_cell in any::<bool>(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        let (source, target) = (pos(0, 0), pos(0, 2));
        if into_text_cell {
            book.set_number_format(SHEET, Range::single(target), "@").unwrap();
        }
        book.set_input(SHEET, source, &format!("'{written}")).unwrap();
        prop_assume!(book.cell(SHEET, source).text == written);
        let mut job = TextToColumns::new(Range::single(source), IN_2026);
        job.split = Split::Delimited {
            delimiters: Vec::new(),
            consecutive: Consecutive::EachSplits,
            qualifier: Qualifier::None,
        };
        job.formats = vec![ColumnFormat::Text];
        job.destination = target;
        book.text_to_columns(SHEET, &job, &AtomicBool::new(false), &AtomicU32::new(0)).unwrap();
        let view = book.cell(SHEET, target);
        prop_assert_eq!(view.kind, ValueKind::Text);
        prop_assert_eq!(view.text, written);
        book.undo().unwrap();
        prop_assert_eq!(book.input(SHEET, target), "");
    }
}
