// Spec: a typed number keeps its first 15 digits, as in Excel, alone or inside a formula. Text
// and numbers that are not typed keep every digit.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};

use zenkai_engine::{Engine, Workbook, XlsxReader, YearlessDates, open_xlsx, open_xlsx_with};
use zenkai_types::{CellPos, Language, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const DATES: YearlessDates = YearlessDates {
    language: Language::Spanish,
    this_year: 2026,
};

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// The number in the file. `=` in a formula takes two numbers this close as equal.
fn stored(file: &[u8], a1: &str) -> f64 {
    let mut archive = zip::ZipArchive::new(Cursor::new(file)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let sheet = roxmltree::Document::parse(&xml).unwrap();
    let cell = sheet
        .descendants()
        .find(|node| node.has_tag_name("c") && node.attribute("r") == Some(a1))
        .unwrap();
    let value = cell.children().find(|node| node.has_tag_name("v"));
    value.unwrap().text().unwrap().parse().unwrap()
}

fn typed(book: &mut Workbook, a1: &str, text: &str) {
    book.enter_typed(SHEET, at(a1), text, DATES).unwrap();
}

#[test]
fn a_typed_number_is_cut_to_fifteen_digits() {
    let mut book = Workbook::new_empty().unwrap();
    typed(&mut book, "A1", "1.004999999999999");
    typed(&mut book, "A2", "1234567890123456");
    typed(&mut book, "A3", "=ROUND(1.004999999999999,2)");
    let file = book.to_xlsx().unwrap();
    assert_eq!(stored(&file, "A1"), 1.00499999999999);
    assert_eq!(stored(&file, "A2"), 1234567890123450.0);
    assert_eq!(book.input(SHEET, at("A3")), "=ROUND(1.00499999999999,2)");
    assert_eq!(book.cell(SHEET, at("A3")).text, "1");
}

#[test]
fn typed_text_keeps_every_digit() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, Range::single(at("A1")), "@")
        .unwrap();
    typed(&mut book, "A1", "4111111111111111");
    typed(&mut book, "A2", "'4111111111111111");
    typed(&mut book, "A3", "Card 4111111111111111");
    typed(&mut book, "A4", "=\"4111111111111111\"");
    assert_eq!(book.cell(SHEET, at("A1")).text, "4111111111111111");
    assert_eq!(book.cell(SHEET, at("A2")).text, "4111111111111111");
    assert_eq!(book.cell(SHEET, at("A3")).text, "Card 4111111111111111");
    assert_eq!(book.cell(SHEET, at("A4")).text, "4111111111111111");
}

#[test]
fn a_filled_formula_is_cut_and_still_moves_its_references() {
    let mut book = Workbook::new_empty().unwrap();
    let range = Range::parse_a1("B1:B2").unwrap();
    book.fill_typed(SHEET, at("B1"), "=A1*1.004999999999999", range, DATES)
        .unwrap();
    assert_eq!(book.input(SHEET, at("B1")), "=A1*1.00499999999999");
    assert_eq!(book.input(SHEET, at("B2")), "=A2*1.00499999999999");
}

#[test]
fn a_formula_typed_with_a_sign_is_cut() {
    let mut book = Workbook::new_empty().unwrap();
    typed(&mut book, "A1", "7");
    typed(&mut book, "B1", "+A1*1.004999999999999");
    typed(&mut book, "B2", "-A1*1.004999999999999");
    typed(&mut book, "B3", "+1234567890123456");
    assert!(book.input(SHEET, at("B1")).ends_with("A1*1.00499999999999"));
    assert_eq!(book.input(SHEET, at("B2")), "=-A1*1.00499999999999");
    assert_eq!(stored(&book.to_xlsx().unwrap(), "B3"), 1234567890123450.0);
}

#[test]
fn each_filled_cell_is_cut_by_its_own_format() {
    for (text_cell, other) in [("B1", "B2"), ("B2", "B1")] {
        let mut book = Workbook::new_empty().unwrap();
        book.set_number_format(SHEET, Range::single(at(text_cell)), "@")
            .unwrap();
        let range = Range::parse_a1("B1:B2").unwrap();
        book.fill_typed(SHEET, at("B1"), "=$A$1*1.004999999999999", range, DATES)
            .unwrap();
        assert_eq!(
            book.cell(SHEET, at(text_cell)).text,
            "=$A$1*1.004999999999999"
        );
        assert_eq!(book.input(SHEET, at(other)), "=$A$1*1.00499999999999");
        book.undo().unwrap();
        assert_eq!(book.cell(SHEET, at(text_cell)).text, "");
        assert_eq!(book.cell(SHEET, at(other)).text, "");
    }
}

#[test]
fn a_cut_number_undoes_redoes_and_reopens() {
    let mut book = Workbook::new_empty().unwrap();
    typed(&mut book, "A1", "7");
    typed(&mut book, "A1", "1.004999999999999");
    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, at("A1")).text, "7");
    book.redo().unwrap();
    typed(&mut book, "A2", "=ROUND(1.004999999999999,2)");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    let mut reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(stored(&reopened.to_xlsx().unwrap(), "A1"), 1.00499999999999);
    typed(&mut reopened, "B1", "1");
    assert_eq!(reopened.cell(SHEET, at("A2")).text, "1");
}

#[test]
fn a_number_that_was_not_typed_keeps_its_digits() {
    let number = 0.1 + 0.2;
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet().write_number(0, 0, number).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source.save(&path).unwrap();
    assert_eq!(stored(&std::fs::read(&path).unwrap(), "A1"), number);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        typed(&mut book, "B1", "1.004999999999999");
        assert_eq!(stored(&book.to_xlsx().unwrap(), "A1"), number);
    }
}
