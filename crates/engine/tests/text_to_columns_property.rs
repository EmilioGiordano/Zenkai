// Issue 413: whatever the column, split and options, Text to Columns either refuses and
// changes nothing, or changes only the cells it reports, counts the cells it overwrites,
// and one undo gives the sheet back exactly. The Text format keeps any string as written.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicU32};

use proptest::prelude::*;
use zenkai_engine::{
    Breaks, ColumnFormat, Consecutive, Delimiter, Engine, ImportDateOrder, Qualifier, Split,
    TextToColumns, Workbook,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);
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

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn a_split_changes_only_what_it_reports_and_one_undo_gives_the_sheet_back(
        column in prop::collection::vec(source_text(), ROWS as usize),
        beside in prop::collection::vec((0..ROWS + 2, 1..COLS, neighbour()), 0..8),
        text_formatted in prop::option::of(1..COLS),
        split in split(),
        formats in prop::collection::vec(format(), 0..4),
        destination in prop::option::of((0..ROWS + 2, 0..COLS + 2)),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        if let Some(col) = text_formatted {
            book.set_number_format(SHEET, Range::new(pos(0, col), pos(ROWS + 2, col)), "@").unwrap();
        }
        for (row, text) in (0..).zip(&column) {
            book.set_input(SHEET, pos(row, 0), text).unwrap();
        }
        for (row, col, text) in &beside {
            book.set_input(SHEET, pos(*row, *col), text).unwrap();
        }
        let before = every_cell(&book);
        let before_inputs = inputs(&book);
        let mut job = TextToColumns::new(Range::new(pos(0, 0), pos(ROWS - 1, 0)));
        job.split = split;
        job.formats = formats;
        if let Some((row, col)) = destination {
            job.destination = pos(row, col);
        }
        let planned = book
            .plan_text_to_columns(SHEET, &job, &AtomicBool::new(false), &AtomicU32::new(0))
            .ok();
        match book.text_to_columns(SHEET, &job, &AtomicBool::new(false), &AtomicU32::new(0)) {
            Err(_) => {
                prop_assert!(planned.is_none());
                prop_assert_eq!(every_cell(&book), before);
            }
            Ok(done) => {
                prop_assert_eq!(planned, Some(done.plan));
                let changed = |at: &CellPos| done.changed.iter().any(|range| range.contains(*at));
                let after_inputs = inputs(&book);
                let outside = |cells: &[(CellPos, String)]| -> Vec<(CellPos, String)> {
                    cells.iter().filter(|(at, _)| !changed(at)).cloned().collect()
                };
                prop_assert_eq!(outside(&after_inputs), outside(&before_inputs));
                let source = done.plan.source;
                let overwritten = before_inputs
                    .iter()
                    .filter(|(at, _)| changed(at) && !source.contains(*at))
                    .count() as u64;
                prop_assert_eq!(done.plan.overwritten, overwritten);
                let after = every_cell(&book);
                book.undo().unwrap();
                prop_assert_eq!(every_cell(&book), before);
                book.redo().unwrap();
                prop_assert_eq!(every_cell(&book), after);
            }
        }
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
        let mut job = TextToColumns::new(Range::single(source));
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
