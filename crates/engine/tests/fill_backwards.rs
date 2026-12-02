// Spec (#420): dragging the fill handle up or left continues the series backwards with
// the same step, repeats copies backwards, shifts formulas backwards and is one undo step.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, FillDirection, FillMode, FillOutlook, Workbook};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn inputs(book: &Workbook, cells: &[&str]) -> Vec<String> {
    cells.iter().map(|a1| book.input(SHEET, pos(a1))).collect()
}

fn column(book: &mut Workbook, top: &str, values: &[&str]) {
    let rows: Vec<Vec<String>> = values.iter().map(|v| vec![v.to_string()]).collect();
    book.set_inputs(SHEET, pos(top), &rows).unwrap();
}

#[test]
fn two_numbers_dragged_up_continue_backwards() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A3", &["1", "2"]);
    book.extend(SHEET, range("A3:A4"), range("A1:A4"), FillMode::Auto)
        .unwrap();
    assert_eq!(
        inputs(&book, &["A1", "A2", "A3", "A4"]),
        ["-1", "0", "1", "2"]
    );
}

#[test]
fn two_numbers_dragged_left_continue_backwards() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(
        SHEET,
        pos("C1"),
        &[vec!["10".to_string(), "20".to_string()]],
    )
    .unwrap();
    book.extend(SHEET, range("C1:D1"), range("A1:D1"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "B1"]), ["-10", "0"]);
}

#[test]
fn one_number_dragged_up_copies_and_with_the_modifier_counts_down_upwards() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A3", &["5"]);
    book.extend(SHEET, range("A3"), range("A1:A3"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "A2"]), ["5", "5"]);
    book.undo().unwrap();
    assert_eq!(
        book.fill_outlook(SHEET, range("A3"), FillDirection::Up),
        FillOutlook::Copies
    );
    book.extend(SHEET, range("A3"), range("A1:A3"), FillMode::Series)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "A2"]), ["3", "4"]);
}

#[test]
fn copies_repeat_the_pattern_backwards() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A4", &["x", "y"]);
    book.extend(SHEET, range("A4:A5"), range("A1:A5"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "A2", "A3"]), ["y", "x", "y"]);
}

#[test]
fn text_ending_in_a_number_counts_down_upwards() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A3", &["Item 3"]);
    book.extend(SHEET, range("A3"), range("A1:A3"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "A2"]), ["Item 1", "Item 2"]);
}

#[test]
fn a_date_dragged_up_goes_back_a_day_at_a_time() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A3"), "1/15/2026").unwrap();
    book.extend(SHEET, range("A3"), range("A1:A3"), FillMode::Auto)
        .unwrap();
    let serial = |a1| book.cell(SHEET, pos(a1)).number;
    assert_eq!(serial("A2"), Some(46_036.0));
    assert_eq!(serial("A1"), Some(46_035.0));
    assert_eq!(
        book.cell(SHEET, pos("A1")).style.num_fmt,
        book.cell(SHEET, pos("A3")).style.num_fmt
    );
}

#[test]
fn formulas_dragged_up_shift_backwards_and_past_row_1_turn_into_ref_errors() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A3", &["=B3*2"]);
    book.extend(SHEET, range("A3"), range("A1:A3"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "A2"]), ["=B1*2", "=B2*2"]);

    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A3", &["=B2"]);
    book.extend(SHEET, range("A3"), range("A1:A3"), FillMode::Auto)
        .unwrap();
    assert_eq!(book.input(SHEET, pos("A2")), "=B1");
    assert!(book.input(SHEET, pos("A1")).contains("#REF!"));
}

#[test]
fn formulas_dragged_left_shift_backwards() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("C1"), "=C2+1").unwrap();
    book.extend(SHEET, range("C1"), range("A1:C1"), FillMode::Auto)
        .unwrap();
    assert_eq!(inputs(&book, &["A1", "B1"]), ["=A2+1", "=B2+1"]);
}

#[test]
fn a_fill_up_is_one_undo_step_and_redo_brings_it_back() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A5", &["1", "2"]);
    book.set_input(SHEET, pos("A2"), "kept").unwrap();
    book.extend(SHEET, range("A5:A6"), range("A1:A6"), FillMode::Auto)
        .unwrap();
    assert_eq!(
        inputs(&book, &["A1", "A2", "A3", "A4"]),
        ["-3", "-2", "-1", "0"]
    );
    book.undo().unwrap();
    assert_eq!(
        inputs(&book, &["A1", "A2", "A3", "A4"]),
        ["", "kept", "", ""]
    );
    book.redo().unwrap();
    assert_eq!(book.input(SHEET, pos("A2")), "-2");
}

#[test]
fn a_diagonal_target_fills_along_the_axis_it_passes_most_as_the_drag_does() {
    let mut book = Workbook::new_empty().unwrap();
    column(&mut book, "A1", &["1", "2"]);
    book.extend(SHEET, range("A1:A2"), range("A1:D3"), FillMode::Auto)
        .unwrap();
    assert_eq!(
        inputs(&book, &["B1", "D1", "B2", "D2", "A3"]),
        ["1", "1", "2", "2", ""]
    );
}
