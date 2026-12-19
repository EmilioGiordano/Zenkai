// Structured references to a table read from the file, through the real open, edit and save.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// A table over A1:B4 with Qty 10, 12 and 14, and D1 = SUM(<table>[Qty]) cached as 36, as
// Excel saves it: shared strings and the table in its own part.
fn table_book(path: &Path, table_name: &str) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (row, (item, qty)) in [("a", 10.0), ("b", 12.0), ("c", 14.0)].iter().enumerate() {
        let row = u32::try_from(row).unwrap() + 1;
        sheet.write_string(row, 0, *item).unwrap();
        sheet.write_number(row, 1, *qty).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new().set_header("Qty"),
    ];
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(0, 0, 3, 1, &table).unwrap();
    sheet
        .write_formula(0, 3, Formula::new("=SUM(Table1[Qty])").set_result("36"))
        .unwrap();
    book.save(path).unwrap();
    rename_table(path, table_name);
}

// rust_xlsxwriter refuses a table name that reads as a cell, so the name is set in the parts.
fn rename_table(path: &Path, table_name: &str) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == "xl/tables/table1.xml" || name == "xl/worksheets/sheet1.xml" {
            let xml = String::from_utf8(bytes).unwrap();
            assert!(xml.contains("Table1"), "{name}: {xml}");
            bytes = xml.replace("Table1", table_name).into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn cell_element(path: &Path, cell: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let start = xml.find(&format!("<c r=\"{cell}\"")).unwrap();
    xml[start..start + xml[start..].find("</c>").unwrap()].to_string()
}

fn sum_survives_open_edit_and_save(reader: XlsxReader, table_name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, table_name);

    let mut opened = open_xlsx_with(&path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    let book = &mut opened.workbook;
    assert_eq!(book.cell(SHEET, at("D1")).text, "36");

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let element = cell_element(&saved, "D1");
    assert!(element.contains("<v>36</v>"), "{element}");
    assert!(!element.contains("t=\"e\""), "{element}");

    book.set_input(SHEET, at("E1"), &format!("=SUM({table_name}[Qty])"))
        .unwrap();
    book.set_input(
        SHEET,
        at("F1"),
        &format!("=SUM({table_name}[[#Data],[Qty]])"),
    )
    .unwrap();
    book.set_input(SHEET, at("B2"), "20").unwrap();
    for cell in ["D1", "E1", "F1"] {
        assert_eq!(book.cell(SHEET, at(cell)).text, "46", "{cell}");
    }
}

#[test]
fn fast_reader_sums_a_table_column() {
    sum_survives_open_edit_and_save(XlsxReader::Fast, "Table1");
}

#[test]
fn ironcalc_reader_sums_a_table_column() {
    sum_survives_open_edit_and_save(XlsxReader::IronCalc, "Table1");
}

#[test]
fn fast_reader_sums_a_table_named_like_a_cell() {
    sum_survives_open_edit_and_save(XlsxReader::Fast, "Tbl1");
}

#[test]
fn ironcalc_reader_sums_a_table_named_like_a_cell() {
    sum_survives_open_edit_and_save(XlsxReader::IronCalc, "Tbl1");
}

// A formula the parser cannot read keeps its text; `Tbl1[]` once came back as the cell `Tbl1`.
#[test]
fn unreadable_references_to_a_table_named_like_a_cell_keep_their_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    for formula in ["=SUM(Tbl1[])", "=SUM(A1[])", "=SUM(tbl1[qty])"] {
        book.set_input(SHEET, at("G1"), formula).unwrap();
        assert_eq!(book.input(SHEET, at("G1")), formula);
    }
}
