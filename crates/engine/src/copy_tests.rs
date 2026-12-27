use zenkai_types::{CellPos, Range, SheetId, StyleChange};

use crate::workbook::{Engine, Workbook};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// A1:C3 with a text that looks like a number, formulas, a format, a bold cell and row 3 hidden;
// D10 reads one of the formulas.
fn orders() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = [
        ["Item", "Qty", "Total"],
        ["pear", "2", "=B2*10"],
        ["'007", "3", "=B3*10"],
    ]
    .map(|row| row.map(str::to_string).to_vec());
    book.set_inputs(SHEET, pos("A1"), &rows).unwrap();
    book.set_input(SHEET, pos("D10"), "=C2").unwrap();
    book.set_number_format(SHEET, range("C2:C3"), "0.00")
        .unwrap();
    book.apply_style(SHEET, range("B2"), StyleChange::Bold(true))
        .unwrap();
    book.set_rows_hidden(SHEET, range("A3"), true).unwrap();
    book
}

fn assert_holds_the_orders(book: &Workbook, cells: [&str; 5]) {
    let [text, bold, hidden_text, total, hidden_total] = cells.map(pos);
    assert_eq!(book.cell(SHEET, text).text, "pear");
    assert!(book.cell(SHEET, bold).style.bold);
    assert_eq!(book.cell(SHEET, hidden_text).text, "007");
    assert!(book.holds_text(SHEET, hidden_text));
    assert_eq!(book.cell(SHEET, total).text, "20.00");
    assert_eq!(book.cell(SHEET, hidden_total).text, "30.00");
}

#[test]
fn a_copy_does_not_move_the_selection_of_the_model() {
    let mut book = orders();
    let second = book.add_sheet().unwrap();
    book.set_input(second, pos("B2"), "9").unwrap();
    book.select_sheet(SHEET);
    let selected = |book: &Workbook| {
        let view = book.model.get_selected_view();
        (view.sheet, view.range)
    };
    let before = selected(&book);
    assert_eq!(book.copy(second, range("B2:C4")).unwrap().text, "9");
    assert_eq!(selected(&book), before);
}

#[test]
fn a_copy_takes_values_formulas_styles_and_hidden_rows() {
    let mut book = orders();
    let copied = book.copy(SHEET, range("A1:C3")).unwrap();
    assert_eq!(
        copied.text,
        "Item\tQty\tTotal\npear\t2\t20.00\n007\t3\t30.00"
    );
    book.paste(SHEET, pos("F1"), &copied, false).unwrap();
    assert_holds_the_orders(&book, ["F2", "G2", "F3", "H2", "H3"]);
    assert_eq!(book.input(SHEET, pos("H2")), "=G2*10");
    assert_eq!(book.input(SHEET, pos("C2")), "=B2*10");
}

#[test]
fn a_cut_moves_the_cells_and_the_formulas_that_read_them() {
    let mut book = orders();
    let copied = book.copy(SHEET, range("A1:C3")).unwrap();
    book.paste(SHEET, pos("F5"), &copied, true).unwrap();
    assert_holds_the_orders(&book, ["F6", "G6", "F7", "H6", "H7"]);
    assert_eq!(book.input(SHEET, pos("H6")), "=G6*10");
    assert_eq!(book.input(SHEET, pos("D10")), "=H6");
    assert_eq!(book.input(SHEET, pos("C2")), "");
}
