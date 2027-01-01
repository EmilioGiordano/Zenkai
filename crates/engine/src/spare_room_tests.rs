use zenkai_types::{CellPos, Range, SheetId, StyleChange};

use crate::workbook::{Engine, Workbook};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn cells_and_spare(book: &Workbook) -> (usize, usize) {
    let cells = &book.model.get_model().workbook.worksheets[0].sheet_data;
    (cells.iter().count(), cells.spare_cells())
}

#[test]
fn undoing_a_large_insertion_of_columns_gives_the_room_of_their_cells_back() {
    const ROWS: usize = 120_000;
    let inputs = vec![vec!["1".to_string()]; ROWS];
    let mut book = Workbook::from_inputs_with_text(&inputs, |_| false).unwrap();
    let column = Range::new(at("A1"), at(&format!("A{ROWS}")));
    book.apply_style(SHEET, column, StyleChange::Bold(true))
        .unwrap();
    book.insert_columns(SHEET, at("B1").col, 10).unwrap();
    assert_eq!(cells_and_spare(&book), (11 * ROWS, 0));
    book.undo().unwrap();
    assert_eq!(cells_and_spare(&book), (ROWS, 0));
    book.redo().unwrap();
    assert_eq!(cells_and_spare(&book), (11 * ROWS, 0));
    // Deleting them keeps it for its own undo, which holds the cells anyway.
    book.delete_columns(SHEET, at("B1").col, 10).unwrap();
    assert_eq!(cells_and_spare(&book), (ROWS, 10 * ROWS));
    book.undo().unwrap();
    assert_eq!(cells_and_spare(&book), (11 * ROWS, 0));
}
