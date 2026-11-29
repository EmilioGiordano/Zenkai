// Spec 381: whatever Goal Seek finds, or fails to find, the workbook it ran on is as it was,
// so Cancel always restores the document; keeping the result is one edit and one undo
// brings the document back.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use proptest::prelude::*;
use zenkai_engine::{Engine, GoalSeek, MAX_ITERATIONS, TOLERANCE, Workbook};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn formula() -> impl Strategy<Value = String> {
    prop_oneof![
        (-9i32..=9, -50i32..=50).prop_map(|(a, b)| format!("=A1*{a}+{b}")),
        (1i32..=9, -50i32..=50).prop_map(|(a, b)| format!("=A1^2*{a}+{b}")),
        (1i32..=9).prop_map(|a| format!("=A1^3-A1*{a}")),
        (1i32..=9).prop_map(|a| format!("=SQRT(ABS(A1))*{a}")),
        (1i32..=9).prop_map(|a| format!("=1/A1*{a}")),
        Just("=\"text\"&A1".to_string()),
        Just("=7".to_string()),
    ]
}

fn snapshot(book: &Workbook) -> Vec<String> {
    (0..6)
        .flat_map(|row| (0..4).map(move |col| (row, col)))
        .map(|(row, col)| {
            let pos = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
            format!(
                "{pos}|{}|{:?}",
                book.input(SHEET, pos),
                book.cell(SHEET, pos)
            )
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn cancel_restores_the_document_and_keep_is_one_undo_step(
        formula in formula(),
        start in -20i32..=20,
        target in -100i32..=100,
    ) {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, at("C1"), "before").unwrap();
        book.set_input(SHEET, at("A1"), &start.to_string()).unwrap();
        book.set_input(SHEET, at("B1"), &formula).unwrap();
        let before = snapshot(&book);
        let request = GoalSeek {
            sheet: SHEET,
            set: at("B1"),
            target: f64::from(target),
            change: at("A1"),
        };

        let end = book.goal_seek(request, &AtomicBool::new(false)).unwrap();

        prop_assert_eq!(snapshot(&book), before.clone());
        prop_assert!(end.iterations <= MAX_ITERATIONS);
        prop_assert_eq!(end.found, end.reached.is_some_and(|value| {
            (value - f64::from(target)).abs() <= TOLERANCE
        }));

        book.set_input(SHEET, at("A1"), &end.input_text).unwrap();
        if end.found {
            let kept = book.cell(SHEET, at("B1")).number.unwrap();
            prop_assert!((kept - f64::from(target)).abs() <= TOLERANCE, "{end:?} {kept}");
        }
        book.undo().unwrap();
        prop_assert_eq!(snapshot(&book), before);
    }
}
