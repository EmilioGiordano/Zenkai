// Spec 362: on random tables with repeated keys, Remove Duplicates keeps exactly the first
// occurrence of each key in order, as a quadratic reference finds them, moves nothing outside
// the range, and one undo gives the range back exactly.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, HeaderRow, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
// The table starts at B2, so row 1, column A and the cells past it frame it.
const TOP: i64 = 1;
const LEFT: i64 = 1;
const MARGIN: i64 = 2;

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

// Values whose shown text repeats in different guises: case, a number against its text, a
// logical against its text, blanks against a formula showing nothing, and errors.
fn value() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "a", "A", "b", "B", "1", "'1", "2", "TRUE", "'true", "", "=\"\"", "=1/0", "=NA()", "0.5",
    ])
    .prop_map(str::to_string)
}

#[derive(Clone, Debug)]
struct Case {
    table: Vec<Vec<String>>,
    keys: Vec<usize>,
    headers: bool,
}

fn case() -> impl Strategy<Value = Case> {
    (1..5usize, 1..25usize).prop_flat_map(|(width, height)| {
        (
            prop::collection::vec(prop::collection::vec(value(), width), height),
            prop::sample::subsequence((0..width).collect::<Vec<_>>(), 1..=width),
            any::<bool>(),
        )
            .prop_map(|(table, keys, headers)| Case {
                table,
                keys,
                headers,
            })
    })
}

fn snapshot(book: &Workbook, rows: i64, cols: i64) -> Vec<(CellPos, String)> {
    (0..rows)
        .flat_map(|row| (0..cols).map(move |col| pos(row, col)))
        .map(|at| {
            (
                at,
                format!("{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)),
            )
        })
        .collect()
}

fn frame(book: &mut Workbook, rows: i64, cols: i64) {
    for row in 0..rows {
        book.set_input(SHEET, pos(row, 0), &format!("left{row}"))
            .unwrap();
        book.set_input(SHEET, pos(row, cols), &format!("right{row}"))
            .unwrap();
    }
    for col in 0..=cols {
        book.set_input(SHEET, pos(0, col), &format!("above{col}"))
            .unwrap();
        book.set_input(SHEET, pos(rows, col), &format!("below{col}"))
            .unwrap();
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn the_first_occurrences_survive_in_order_and_undo_restores_the_range(case in case()) {
        let height = case.table.len() as i64;
        let width = case.table[0].len() as i64;
        let mut book = Workbook::new_empty().unwrap();
        frame(&mut book, TOP + height, LEFT + width);
        for (row, values) in (TOP..).zip(&case.table) {
            for (col, value) in (LEFT..).zip(values) {
                if !value.is_empty() {
                    book.set_input(SHEET, pos(row, col), value).unwrap();
                }
            }
        }
        let (rows, cols) = (TOP + height + MARGIN, LEFT + width + MARGIN);
        let before = snapshot(&book, rows, cols);
        let header_rows = i64::from(case.headers);
        let data: Vec<i64> = (TOP + header_rows..TOP + height).collect();
        let key_of = |book: &Workbook, row: i64| -> Vec<String> {
            case.keys
                .iter()
                .map(|key| book.cell(SHEET, pos(row, LEFT + *key as i64)).text.to_lowercase())
                .collect()
        };
        let mut survivors: Vec<i64> = Vec::new();
        for row in &data {
            if !survivors.iter().any(|kept| key_of(&book, *kept) == key_of(&book, *row)) {
                survivors.push(*row);
            }
        }
        let inputs_of = |book: &Workbook, row: i64| -> Vec<String> {
            (LEFT..LEFT + width).map(|col| book.input(SHEET, pos(row, col))).collect()
        };
        let expected: Vec<Vec<String>> = survivors.iter().map(|row| inputs_of(&book, *row)).collect();
        let target = Range::new(pos(TOP, LEFT), pos(TOP + height - 1, LEFT + width - 1));
        let keys: Vec<ColIdx> = case.keys.iter().map(|key| ColIdx::clamped(LEFT + *key as i64)).collect();
        let headers = if case.headers { HeaderRow::Present } else { HeaderRow::Absent };
        let result = book.remove_duplicate_rows(SHEET, target, headers, &keys).unwrap();

        prop_assert_eq!(u64::from(result.removed + result.remaining), data.len() as u64);
        prop_assert_eq!(result.remaining as usize, survivors.len());
        prop_assert_eq!(result.hidden_removed, 0);
        for (row, kept) in data.iter().zip(&expected) {
            prop_assert_eq!(&inputs_of(&book, *row), kept);
        }
        for row in &data[survivors.len()..] {
            prop_assert!(inputs_of(&book, *row).iter().all(String::is_empty));
        }
        let after = snapshot(&book, rows, cols);
        for (old, new) in before.iter().zip(&after) {
            let data_cell = target.contains(old.0) && old.0.row.get() as i64 >= TOP + header_rows;
            if !data_cell {
                prop_assert_eq!(old, new);
            }
        }

        // The freed rows are blank and match each other, so the second run covers the kept rows.
        let kept_rows = i64::from(result.remaining) + header_rows;
        let kept = Range::new(pos(TOP, LEFT), pos(TOP + kept_rows - 1, LEFT + width - 1));
        let again = book.remove_duplicate_rows(SHEET, kept, headers, &keys).unwrap();
        prop_assert_eq!(again.removed, 0);
        prop_assert_eq!(again.remaining, result.remaining);
        if result.removed > 0 {
            book.undo().unwrap();
            prop_assert_eq!(snapshot(&book, rows, cols), before);
            book.redo().unwrap();
            prop_assert_eq!(snapshot(&book, rows, cols), after);
        } else {
            prop_assert_eq!(after, before);
        }
    }
}
