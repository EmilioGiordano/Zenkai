// Spec: a table part writes a line break in the name of a column as `_x000a_`, and the column is
// still the one its header cell and the formulas name (#1163).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const DATA: SheetId = SheetId(0);
const TABLE_PART: &str = "xl/tables/table1.xml";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// Ventas over A1:C4, with 2, 3 and 4 below `header` and their double in Twice, which the table
// calculates. E1 sums them. The table part holds the name of the column as `escaped`.
fn write(path: &Path, header: &str, escaped: &str) {
    let mut source = Source::new();
    let data = source.add_worksheet();
    let twice = || Formula::new(format!("=Ventas[[#This Row],[{header}]]*2"));
    let columns = [
        TableColumn::new().set_header("Name"),
        TableColumn::new().set_header(header),
        TableColumn::new().set_header("Twice").set_formula(twice()),
    ];
    let table = Table::new().set_name("Ventas").set_columns(&columns);
    data.add_table(0, 0, 3, 2, &table).unwrap();
    for (row, value, double) in [(1, 2.0, "4"), (2, 3.0, "6"), (3, 4.0, "8")] {
        data.write_string(row, 0, "x").unwrap();
        data.write_number(row, 1, value).unwrap();
        data.write_formula(row, 2, twice().set_result(double))
            .unwrap();
    }
    let sum = Formula::new(format!("=SUM(Ventas[{header}])")).set_result("9");
    data.write_formula(0, 4, sum).unwrap();
    source.save(path).unwrap();
    name_second_column(path, escaped);
}

fn name_second_column(path: &Path, escaped: &str) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name == TABLE_PART {
            let xml = String::from_utf8(body).unwrap();
            let (before, rest) = xml.split_once(r#"id="2" name=""#).unwrap();
            let (_, after) = rest.split_once('"').unwrap();
            body = format!(r#"{before}id="2" name="{escaped}"{after}"#).into_bytes();
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&body).unwrap();
    }
    writer.finish().unwrap();
}

fn opened(path: &Path, reader: XlsxReader) -> Workbook {
    open_xlsx_with(path, reader).unwrap().workbook
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn table_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(TABLE_PART).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

fn shown(book: &Workbook, cell: &str) -> String {
    book.cell(DATA, at(cell)).text
}

// Each header with how the table part writes it.
const NAMES: [(&str, &str); 4] = [
    ("a\nb", "a_x000a_b"),
    ("a\nb", "a_x000A_b"),
    ("a\nb", "a&#10;b"),
    ("a_x000a_b", "a_x005F_x000a_b"),
];

#[test]
fn a_formula_follows_the_cells_of_a_column_with_a_line_break() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        for (header, escaped) in NAMES {
            let case = format!("{escaped}, {reader:?}");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            write(&path, header, escaped);
            let mut book = opened(&path, reader);
            assert_eq!(shown(&book, "B1"), header, "{case}");
            book.set_input(DATA, at("B2"), "5").unwrap();
            assert_eq!(shown(&book, "C2"), "10", "{case}");
            assert_eq!(shown(&book, "E1"), "12", "{case}");
        }
    }
}

#[test]
fn an_edit_elsewhere_keeps_the_table_and_the_name_as_the_file_wrote_it() {
    for (header, escaped) in NAMES {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write(&path, header, escaped);
        let mut book = opened(&path, XlsxReader::Fast);
        book.set_input(DATA, at("G9"), "7").unwrap();
        assert_eq!(save(&book, &path), [], "{escaped}");
        let table = table_part(&path);
        assert!(table.contains(&format!(r#"name="{escaped}""#)), "{table}");

        let mut again = opened(&path, XlsxReader::Fast);
        again.set_input(DATA, at("B2"), "5").unwrap();
        assert_eq!(shown(&again, "E1"), "12", "{escaped}");
        assert_eq!(save(&again, &path), [], "{escaped}");
    }
}

#[test]
fn a_new_text_names_a_column_that_had_a_line_break_and_undo_gives_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write(&path, "a\nb", "a_x000a_b");
    let mut book = opened(&path, XlsxReader::Fast);
    book.set_input(DATA, at("B1"), "Amount").unwrap();
    assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Amount])");
    assert_eq!(save(&book, &path), []);
    let table = table_part(&path);
    assert!(table.contains(r#"name="Amount""#), "{table}");
    assert!(table.contains("[Amount]]*2"), "{table}");

    book.undo().unwrap();
    assert_eq!(shown(&book, "B1"), "a\nb");
    assert_eq!(save(&book, &path), []);
    let table = table_part(&path);
    assert!(table.contains(r#"name="a_x000a_b""#), "{table}");
}

#[test]
fn a_column_inserted_beside_one_with_a_line_break_keeps_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write(&path, "a\nb", "a_x000a_b");
    let mut book = opened(&path, XlsxReader::Fast);
    book.insert_columns(DATA, at("B1").col, 1).unwrap();
    assert_eq!(shown(&book, "C1"), "a\nb");
    assert_eq!(save(&book, &path), []);
    let table = table_part(&path);
    assert!(table.contains(r#"name="a_x000a_b""#), "{table}");
    let mut again = opened(&path, XlsxReader::Fast);
    again.set_input(DATA, at("C2"), "5").unwrap();
    assert_eq!(shown(&again, "D2"), "10");
}
