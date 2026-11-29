// Spec 381: Goal Seek brings a formula to a target by changing one number, with Excel's
// absolute 0.001 tolerance and at most 100 trial values. Trial values live in a copy of the
// workbook; keeping the result is one ordinary edit.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use zenkai_engine::{
    Engine, EngineError, GoalCell, GoalSeek, GoalSeekEnd, MAX_ITERATIONS, TOLERANCE, Workbook,
};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn typed(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in cells {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

// A loan of 20000 over 60 months at 6 percent a year, as in the Excel example.
fn loan() -> Workbook {
    typed(&[
        ("B1", "0.06"),
        ("B2", "60"),
        ("B3", "20000"),
        ("B4", "=PMT(B1/12,B2,B3)"),
    ])
}

fn seek(book: &Workbook, set: &str, target: f64, change: &str) -> GoalSeekEnd {
    let request = GoalSeek {
        sheet: SHEET,
        set: at(set),
        target,
        change: at(change),
    };
    book.goal_seek(request, &AtomicBool::new(false)).unwrap()
}

fn number(book: &Workbook, cell: &str) -> f64 {
    book.cell(SHEET, at(cell)).number.unwrap()
}

// Every input and view of the top left block.
fn snapshot(book: &Workbook) -> Vec<String> {
    (0..8)
        .flat_map(|row| (0..4).map(move |col| (row, col)))
        .map(|(row, col)| {
            let pos = CellPos::new(
                zenkai_types::RowIdx::clamped(row),
                zenkai_types::ColIdx::clamped(col),
            );
            format!(
                "{pos}|{}|{:?}",
                book.input(SHEET, pos),
                book.cell(SHEET, pos)
            )
        })
        .collect()
}

#[test]
fn a_loan_payment_rate_matches_the_one_excel_finds() {
    let book = loan();
    assert!((number(&book, "B4") + 386.656).abs() < 0.001);
    let end = seek(&book, "B4", -400.0, "B1");
    assert!(end.found);
    assert!((end.input - 0.0742).abs() < 0.001, "{end:?}");
    assert!((end.input - 0.074_200_957_9).abs() < 2e-6, "{end:?}");
    let reached = end.reached.unwrap();
    assert!((reached + 400.0).abs() <= TOLERANCE, "{end:?}");
    assert!(end.iterations <= MAX_ITERATIONS);
    assert!(!end.reached_text.is_empty());
}

#[test]
fn the_term_can_be_the_changing_cell_too() {
    let book = loan();
    let end = seek(&book, "B4", -500.0, "B2");
    assert!(end.found);
    assert!((end.reached.unwrap() + 500.0).abs() <= TOLERANCE);
}

#[test]
fn a_solve_leaves_the_workbook_and_its_undo_history_as_they_were() {
    let mut book = loan();
    book.set_input(SHEET, at("C1"), "last edit").unwrap();
    let before = snapshot(&book);
    let end = seek(&book, "B4", -400.0, "B1");
    assert!(end.found);
    assert_eq!(snapshot(&book), before);
    assert_eq!(book.input(SHEET, at("B1")), "0.06");
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("C1")), "");
    assert_eq!(book.input(SHEET, at("B1")), "0.06");
}

#[test]
fn keeping_the_result_is_one_undo_step_that_restores_the_cell() {
    let mut book = loan();
    let end = seek(&book, "B4", -400.0, "B1");
    book.set_input(SHEET, at("B1"), &end.input_text).unwrap();
    assert!((number(&book, "B4") + 400.0).abs() <= TOLERANCE);
    assert_eq!(number(&book, "B1"), end.input);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("B1")), "0.06");
    assert!((number(&book, "B4") + 386.656).abs() < 0.001);
}

#[test]
fn a_target_no_input_reaches_ends_not_found_on_the_closest_value() {
    let book = typed(&[("A1", "3"), ("B1", "=A1^2")]);
    let end = seek(&book, "B1", -1.0, "A1");
    assert!(!end.found);
    assert!(end.iterations <= MAX_ITERATIONS);
    let reached = end.reached.unwrap();
    assert!(reached >= 0.0 && reached < 9.0, "{end:?}");
    assert!(end.input.abs() < 3.0, "{end:?}");
    assert_eq!(book.input(SHEET, at("A1")), "3");
}

#[test]
fn a_formula_that_gives_text_ends_not_found_with_its_text() {
    let book = typed(&[("A1", "3"), ("B1", "=\"total \"&A1")]);
    let end = seek(&book, "B1", 10.0, "A1");
    assert!(!end.found);
    assert_eq!(end.reached, None);
    assert_eq!(end.reached_text, "total 3");
    assert_eq!(end.iterations, 0);
}

#[test]
fn a_formula_that_gives_an_error_ends_not_found_with_its_code() {
    let book = typed(&[("A1", "0"), ("B1", "=1/A1")]);
    let end = seek(&book, "B1", 10.0, "A1");
    assert!(!end.found);
    assert_eq!(end.reached, None);
    assert_eq!(end.reached_text, "#DIV/0!");
}

#[test]
fn a_formula_that_does_not_depend_on_the_cell_ends_not_found_after_the_limit() {
    let book = typed(&[("A1", "3"), ("B1", "=7")]);
    let end = seek(&book, "B1", 10.0, "A1");
    assert!(!end.found);
    assert_eq!(end.reached, Some(7.0));
    assert!(end.iterations <= MAX_ITERATIONS);
}

#[test]
fn a_start_already_on_target_is_found_without_trying_anything() {
    let book = typed(&[("A1", "5"), ("B1", "=A1*2")]);
    let end = seek(&book, "B1", 10.0, "A1");
    assert!(end.found);
    assert_eq!(end.iterations, 0);
    assert_eq!(end.input, 5.0);
}

#[test]
fn a_cancelled_solve_reports_it_and_changes_nothing() {
    let book = loan();
    let before = snapshot(&book);
    let request = GoalSeek {
        sheet: SHEET,
        set: at("B4"),
        target: -400.0,
        change: at("B1"),
    };
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        book.goal_seek(request, &cancelled),
        Err(EngineError::Cancelled)
    ));
    assert_eq!(snapshot(&book), before);
}

#[test]
fn a_changing_cell_that_is_not_a_number_is_refused() {
    let book = typed(&[("A1", "word"), ("B1", "=LEN(A1)")]);
    let request = GoalSeek {
        sheet: SHEET,
        set: at("B1"),
        target: 9.0,
        change: at("A1"),
    };
    assert!(matches!(
        book.goal_seek(request, &AtomicBool::new(false)),
        Err(EngineError::Rejected(_))
    ));
}

#[test]
fn cells_are_told_apart_for_the_dialog() {
    let book = typed(&[
        ("A1", "5"),
        ("A2", "text"),
        ("A3", "=A1*2"),
        ("C1", "=SEQUENCE(3)"),
    ]);
    assert_eq!(book.goal_seek_cell(SHEET, at("A1")), GoalCell::Number);
    assert_eq!(book.goal_seek_cell(SHEET, at("A2")), GoalCell::Other);
    assert_eq!(book.goal_seek_cell(SHEET, at("A9")), GoalCell::Other);
    assert_eq!(book.goal_seek_cell(SHEET, at("A3")), GoalCell::Formula);
    assert_eq!(book.goal_seek_cell(SHEET, at("C1")), GoalCell::InArray);
    assert_eq!(book.goal_seek_cell(SHEET, at("C3")), GoalCell::InArray);
}

#[test]
fn a_merged_cell_is_told_apart() {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 5.0).unwrap();
    sheet
        .merge_range(2, 0, 2, 1, "merged", &rust_xlsxwriter::Format::new())
        .unwrap();
    let book = Workbook::from_xlsx_bytes(&source.save_to_buffer().unwrap(), "m").unwrap();
    assert_eq!(book.goal_seek_cell(SHEET, at("A1")), GoalCell::Number);
    assert_eq!(book.goal_seek_cell(SHEET, at("A3")), GoalCell::Merged);
    assert_eq!(book.goal_seek_cell(SHEET, at("B3")), GoalCell::Merged);
}
