// Issue 422: converting text numbers and undoing restores every cell and format.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn snapshot(book: &Workbook) -> Vec<String> {
    (0..4)
        .flat_map(|row| (0..4).map(move |col| pos(row, col)))
        .map(|at| format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

fn text_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("49".to_string()),
        Just(" 30 ".to_string()),
        Just("0049".to_string()),
        Just("0.5".to_string()),
        Just("$1,200".to_string()),
        Just("12%".to_string()),
        Just("1E3".to_string()),
        Just("-5".to_string()),
        Just("+5".to_string()),
        Just("(120)".to_string()),
        Just("1,234.50".to_string()),
        Just("1.234".to_string()),
        Just("1,234".to_string()),
        Just("12345678901234567".to_string()),
        Just("apple".to_string()),
        Just("12 apples".to_string()),
        Just("2024-03-02".to_string()),
        Just("".to_string()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn convert_then_undo_restores_every_cell_and_format(cells in prop::collection::vec(text_strategy(), 0..16)) {
        let rows: Vec<Vec<String>> = cells.chunks(4).map(|chunk| {
            let mut row = chunk.to_vec();
            while row.len() < 4 {
                row.push(String::new());
            }
            row
        }).collect();
        let rows: Vec<Vec<String>> = if rows.is_empty() { vec![vec![String::new(); 4]] } else { rows };
        let mut book = Workbook::from_inputs_with_text(&rows, |_| true).unwrap();
        let before = snapshot(&book);
        let converted: u64 = (0..4).flat_map(|row| (0..4).map(move |col| pos(row, col)))
            .filter(|at| book.number_text_flag(SHEET, *at))
            .count() as u64;
        let end = pos(rows.len() as i64 - 1, 3);
        let outcome = book.convert_number_text(SHEET, Range::new(pos(0, 0), end)).unwrap();
        eprintln!(
            "cells={} flagged={} converted={} kept={}",
            rows.len() * 4, converted, outcome.converted, outcome.skipped(),
        );
        prop_assert_eq!(outcome.merged, 0);
        prop_assert_eq!(
            outcome.converted + outcome.kept_zeros + outcome.kept_long + outcome.ambiguous,
            converted
        );
        book.undo().unwrap();
        prop_assert_eq!(snapshot(&book), before);
    }
}
