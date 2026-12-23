// Whatever formula is typed, either reader opens the file it is saved in with the same formula
// and values.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const ROWS: i64 = 4;
// Each formula has room for the 4 rows and 2 columns it may spill over.
const FORMULA_COLUMNS: [i64; 3] = [3, 6, 9];
const SHOWN_ROWS: i64 = 8;
const SHOWN_COLUMNS: i64 = 12;

fn range() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => prop::sample::select(vec!["A1:A4", "B1:B4", "$A$1:$A$4", "B$1:B$4"]),
        1 => prop::sample::select(vec!["A1:B4", "A:A", "A1:B1"]),
    ]
    .prop_map(str::to_string)
}

fn leaf() -> impl Strategy<Value = String> {
    prop_oneof![
        5 => range(),
        2 => range().prop_map(|r| format!("@{r}")),
        2 => prop::sample::select(vec!["A1", "$B$2", "2", "0", "\"x\""]).prop_map(str::to_string),
    ]
}

// One operation over a whole column would be a spill of a million rows.
fn operand() -> impl Strategy<Value = String> {
    leaf().prop_map(|text| text.replace("A:A", "A1:A4"))
}

fn expression() -> impl Strategy<Value = String> {
    operand().prop_recursive(3, 12, 3, |inner| {
        let pair = || (inner.clone(), inner.clone());
        prop_oneof![
            3 => inner.clone().prop_map(|a| format!("ABS({a})")),
            3 => (pair(), prop::sample::select(vec!["*", "+", ">", "="]))
                .prop_map(|((a, b), operator)| format!("({a}{operator}{b})")),
            2 => inner.clone().prop_map(|a| format!("SUM({a})")),
            1 => inner.clone().prop_map(|a| format!("MAX({a})")),
            2 => inner.clone().prop_map(|a| format!("SUMPRODUCT({a})")),
            2 => (pair(), inner.clone()).prop_map(|((a, b), c)| format!("IF({a},{b},{c})")),
            1 => pair().prop_map(|(a, b)| format!("IFERROR({a},{b})")),
            1 => inner.clone().prop_map(|a| format!("INDEX({a},2)")),
            1 => pair().prop_map(|(a, b)| format!("MATCH({a},{b},0)")),
            1 => inner.clone().prop_map(|a| format!("ROWS({a})")),
        ]
    })
}

fn formula() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => expression().prop_map(|text| format!("={text}")),
        1 => leaf().prop_map(|r| format!("=SUM({r})")),
        1 => leaf().prop_map(|a| format!("=COUNTIF(A:B,{})", a.replace("A:A", "A1"))),
    ]
}

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn shown(book: &Workbook) -> Vec<(String, String)> {
    (0..SHOWN_ROWS)
        .flat_map(|row| (0..SHOWN_COLUMNS).map(move |col| pos(row, col)))
        .map(|at| (book.input(SHEET, at), book.cell(SHEET, at).text))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn typed_formulas_reopen_as_they_were(
        formulas in prop::collection::vec((formula(), 0..ROWS), FORMULA_COLUMNS.len()),
        values in prop::collection::vec(-3i32..5, 8),
        edited in (0..ROWS, 0..2i64, -9i32..9),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        for (index, value) in (0..).zip(&values) {
            book.set_input(SHEET, pos(index / 2, index % 2), &value.to_string()).unwrap();
        }
        for (col, (text, row)) in FORMULA_COLUMNS.into_iter().zip(&formulas) {
            book.set_input(SHEET, pos(*row, col), text).unwrap();
        }
        let before = shown(&book);
        let (row, col, value) = edited;
        book.set_input(SHEET, pos(row, col), &value.to_string()).unwrap();
        let after = shown(&book);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("typed.xlsx");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        for reader in [XlsxReader::IronCalc, XlsxReader::Fast] {
            let opened = open_xlsx_with(&path, reader).unwrap();
            prop_assert_eq!(&opened.fallback, &None);
            prop_assert_eq!(&shown(&opened.workbook), &after, "{:?}", formulas);
        }
        book.undo().unwrap();
        prop_assert_eq!(&shown(&book), &before, "{:?}", formulas);
    }
}
