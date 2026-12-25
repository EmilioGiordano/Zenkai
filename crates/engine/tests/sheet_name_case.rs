// Spec: a formula or a defined name that spells a sheet in another case reads that sheet, and
// shows its name as the sheet does, as in Excel.
#![allow(clippy::unwrap_used)]

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const READER: SheetId = SheetId(0);
const SALES: SheetId = SheetId(1);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn assert_reads(book: &Workbook, sheet: &str, value: i32, when: &str) {
    let shown = |a1| book.cell(READER, at(a1)).text;
    assert_eq!(
        book.input(READER, at("A1")),
        format!("={sheet}!A1+1"),
        "{when}"
    );
    assert_eq!(shown("A1"), (value + 1).to_string(), "{when}");
    assert_eq!(shown("A2"), value.to_string(), "the name, {when}");
}

#[test]
fn a_sheet_spelled_in_another_case_is_read_through_open_edit_rename_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let mut source = Source::new();
    let reader = source.add_worksheet();
    let sum = Formula::new("=sales!A1+1").set_result("42");
    reader.write_formula(0, 0, sum).unwrap();
    let total = Formula::new("=total").set_result("41");
    reader.write_formula(1, 0, total).unwrap();
    let sales = source.add_worksheet();
    sales.set_name("Sales").unwrap();
    sales.write_number(0, 0, 41).unwrap();
    source.define_name("total", "=SALES!$A$1").unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(SALES, at("A1"), "9").unwrap();
    assert_reads(&book, "Sales", 9, "opened and edited");
    book.undo().unwrap();
    assert_reads(&book, "Sales", 41, "undone");

    book.rename_sheet(SALES, "Orders").unwrap();
    assert_reads(&book, "Orders", 41, "renamed");
    book.undo().unwrap();
    assert_reads(&book, "Sales", 41, "rename undone");

    book.set_input(READER, at("A1"), "=sALES!A1+1").unwrap();
    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Copy).unwrap()).unwrap();
    let again = open_xlsx(&saved).unwrap().workbook;
    assert_reads(&again, "Sales", 41, "saved and opened");
}
