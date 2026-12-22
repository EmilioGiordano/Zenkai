// Edits, undo and redo over a file whose plain formulas take array arguments: what is shown is
// always what a full evaluation of the saved file gives, and undo gives back what was shown.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::Workbook as Source;
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const ROWS: i64 = 4;
const EDITED_COLUMNS: i64 = 2;
const SHOWN_COLUMNS: i64 = 5;

const FORMULAS: [(u32, u16, &str); 11] = [
    (0, 2, "=SUMPRODUCT(ABS(A1:A4))"),
    (1, 2, "=SUMPRODUCT((ABS(A1:A4)>2)*(B1:B4=1))"),
    (2, 2, "=MAX(INDEX(ABS(A1:B4),0))"),
    (3, 2, "=SUMXMY2(ABS(A1:A4),B1:B4)"),
    (0, 3, "=SUM(ABS(A1:A4))"),
    (1, 3, "=LOOKUP(2,ABS(A1:A4),B1:B4)"),
    (2, 3, "=SUMPRODUCT(IF(A1:A4>0,ABS(B1:B4),1))"),
    (3, 3, "=SUMPRODUCT(ABS(C1:C3))"),
    (0, 4, "=SUM(A1:A4*B1:B4)"),
    (1, 4, "=INDEX(IF($A$1>0,A1:A4,B1:B4),3)"),
    (2, 4, "=SUMPRODUCT(B1:B4*SUM(ABS(A1:A4)))"),
];

#[derive(Clone, Debug)]
enum Op {
    Set(i64, i64, &'static str),
    Undo,
    Redo,
}

fn op() -> impl Strategy<Value = Op> {
    let input = prop::sample::select(vec![
        "",
        "1",
        "-2",
        "3.5",
        "-7",
        "x",
        "TRUE",
        "=1/0",
        "=SUMPRODUCT(ABS(@B1:B4))",
        "=ROWS(ABS(B1:B3))",
    ]);
    // A formula goes in column A, as it reads column B.
    let set = (0..ROWS, 0..EDITED_COLUMNS, input)
        .prop_map(|(row, col, text)| Op::Set(row, if text.contains("B1") { 0 } else { col }, text));
    prop_oneof![
        5 => set,
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn write_source(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (row, value) in (0..).zip([1.0, -2.0, 3.0, -4.0]) {
        sheet.write_number(row, 0, value).unwrap();
        sheet.write_number(row, 1, -value).unwrap();
    }
    for (row, col, formula) in FORMULAS {
        sheet.write_formula(row, col, formula).unwrap();
    }
    book.save(path).unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn shown(book: &Workbook) -> Vec<(String, String)> {
    (0..ROWS)
        .flat_map(|row| (0..SHOWN_COLUMNS).map(move |col| pos(row, col)))
        .map(|at| (book.input(SHEET, at), book.cell(SHEET, at).text))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn edits_and_undo_agree_with_a_full_evaluation_of_the_saved_file(
        ops in prop::collection::vec(op(), 1..10),
        fast in any::<bool>(),
    ) {
        let reader = if fast { XlsxReader::Fast } else { XlsxReader::IronCalc };
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.xlsx");
        write_source(&source);
        let mut book = open(&source, reader);
        let mut history = vec![shown(&book)];
        let mut current = 0;
        for (step, op) in ops.iter().enumerate() {
            match op {
                Op::Set(row, col, text) => {
                    if book.input(SHEET, pos(*row, *col)) == *text {
                        continue;
                    }
                    book.set_input(SHEET, pos(*row, *col), text).unwrap();
                    current += 1;
                    history.truncate(current);
                    history.push(shown(&book));
                }
                Op::Undo if current > 0 => {
                    book.undo().unwrap();
                    current -= 1;
                }
                Op::Redo if current + 1 < history.len() => {
                    book.redo().unwrap();
                    current += 1;
                }
                Op::Undo | Op::Redo => continue,
            }
            prop_assert_eq!(&shown(&book), &history[current]);
            let saved = dir.path().join(format!("saved{step}.xlsx"));
            save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
            prop_assert_eq!(&shown(&open(&saved, reader)), &history[current]);
        }
    }
}
