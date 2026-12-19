// A typed formula with text left after the expression is stored as typed and evaluates to
// #ERROR!, like any other formula that does not parse, never as a shorter formula (#605).
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);

const LEFT_OVER: [&str; 5] = [
    "=CELL(\"address\";A1)",
    "=INDEX(B1:B5;2)",
    "=B1:B2 B2:B3",
    "=SUM(B1:B5))",
    "=B1;B2",
];

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn book_with_numbers() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for row in 1..=5 {
        book.set_input(SHEET, pos(&format!("B{row}")), &row.to_string())
            .unwrap();
    }
    book
}

fn assert_kept_as_typed(book: &Workbook, cell: &str, typed: &str) {
    assert_eq!(book.input(SHEET, pos(cell)), typed);
    let view = book.cell(SHEET, pos(cell));
    assert_eq!(view.kind, ValueKind::Error, "{typed}");
    assert_eq!(view.text, "#ERROR!", "{typed}");
}

#[test]
fn a_typed_formula_with_text_left_over_keeps_its_text() {
    let mut book = book_with_numbers();
    for typed in LEFT_OVER {
        book.set_input(SHEET, pos("D1"), typed).unwrap();
        assert_kept_as_typed(&book, "D1", typed);
        book.undo().unwrap();
        book.redo().unwrap();
        assert_kept_as_typed(&book, "D1", typed);
    }
}

#[test]
fn written_formulas_with_text_left_over_keep_their_text() {
    let mut book = book_with_numbers();
    let rows: Vec<Vec<String>> = LEFT_OVER
        .iter()
        .map(|typed| vec![typed.to_string()])
        .collect();
    book.set_inputs(SHEET, pos("D1"), &rows).unwrap();
    for (row, typed) in LEFT_OVER.iter().enumerate() {
        assert_kept_as_typed(&book, &format!("D{}", row + 1), typed);
    }
}
