// Spec: PROB pairs the cells of its ranges by position and leaves out a pair with a blank or a text
// (measured in Excel 16, #1064), as typed, after an edit and undone.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

#[test]
fn prob_pairs_by_row_and_leaves_out_what_has_no_two_numbers() {
    let mut book = Workbook::new_empty().unwrap();
    for (row, (value, probability)) in
        (1..).zip([("1", "0.2"), ("", "0.3"), ("2", "0.5"), ("3", "")])
    {
        book.set_input(SHEET, at(&format!("A{row}")), value)
            .unwrap();
        book.set_input(SHEET, at(&format!("B{row}")), probability)
            .unwrap();
    }
    book.set_input(SHEET, at("D1"), "=PROB(A1:A4,B1:B4,2)")
        .unwrap();
    let shown = |book: &Workbook| book.cell(SHEET, at("D1")).text;
    assert_eq!(shown(&book), "#NUM!");

    for (cell, input, expected) in [
        ("B4", "0.3", "0.5"),
        ("A2", "x", "0.5"),
        ("B2", "", "0.5"),
        ("A4", "", "#NUM!"),
    ] {
        book.set_input(SHEET, at(cell), input).unwrap();
        assert_eq!(shown(&book), expected, "{cell} = {input}");
    }
    book.undo().unwrap();
    assert_eq!(shown(&book), "0.5");
}
