// Spec: a formula over a range or a list of criteria gives the same value typed, saved and opened
// again, and one that a file holds as plain reads the cell of its row, but for SUMPRODUCT.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

const DATA: [(&str, [&str; 4]); 4] = [
    ("A", ["1", "2", "2", "4"]),
    ("B", ["10", "20", "30", "40"]),
    ("C", ["1", "2", "9", "9"]),
    ("F", ["box", "abc", "fox", "12ab"]),
];

// Every formula sits in row 2, one per column from H.
const FORMULA_ROW: u32 = 1;
const FIRST_COLUMN: u16 = 7;

// Formula, value typed and value as a plain formula of a file.
const FORMULAS: &[(&str, &str, &str)] = &[
    ("SUMPRODUCT(--ISNUMBER(SEARCH(\"x\",F1:F4)))", "2", "2"),
    ("SUM(--(A1:A3>1))", "2", "1"),
    ("MAX(LEN(F1:F4))", "4", "3"),
    ("SUMPRODUCT(1/COUNTIF(A1:A4,A1:A4))", "3", "3"),
    ("SUM(COUNTIF(A1:A3,A1:A3))", "5", "2"),
    ("SUM(COUNTIF(A1:A4,C1:C2))", "3", "2"),
    ("SUM(COUNTIFS(A1:A4,C1:C2))", "3", "2"),
    ("SUM(SUMIF(A1:A4,C1:C2,B1:B4))", "60", "50"),
    ("SUM(SUMIFS(B1:B4,A1:A4,C1:C2))", "60", "50"),
    ("SUM(AVERAGEIF(A1:A4,C1:C2,B1:B4))", "35", "25"),
    ("SUM(AVERAGEIFS(B1:B4,A1:A4,C1:C2))", "35", "25"),
    ("SUM(MAXIFS(B1:B4,A1:A4,C1:C2))", "40", "30"),
    ("SUM(MINIFS(B1:B4,A1:A4,C1:C2))", "30", "20"),
];

// As a plain formula MATCH takes one cell, checked against Excel in excel_plain_formulas.rs.
const TYPED_ONLY: (&str, &str) = ("INDEX(A1:A3,MATCH(1,(A1:A3>1)*1,0))", "2");

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn formula_cell(index: u16) -> CellPos {
    CellPos::new(
        RowIdx::new(FORMULA_ROW).unwrap(),
        ColIdx::new(FIRST_COLUMN + index).unwrap(),
    )
}

fn enter_data(book: &mut Workbook) {
    for (column, values) in DATA {
        for (row, value) in (1..).zip(values) {
            book.set_input(SHEET, at(&format!("{column}{row}")), value)
                .unwrap();
        }
    }
}

// Changes every cell the formulas read and changes it back, so no value saved in the file counts.
fn recalculate(book: &mut Workbook) {
    for (column, values) in DATA {
        for row in 1..=values.len() {
            book.set_input(SHEET, at(&format!("{column}{row}")), "0")
                .unwrap();
        }
    }
    enter_data(book);
}

fn typed_formulas() -> impl Iterator<Item = (&'static str, &'static str)> {
    FORMULAS
        .iter()
        .map(|(formula, typed, _)| (*formula, *typed))
        .chain([TYPED_ONLY])
}

fn check_typed(book: &Workbook, when: &str) {
    for (index, (formula, value)) in (0..).zip(typed_formulas()) {
        let cell = formula_cell(index);
        assert_eq!(book.cell(SHEET, cell).text, value, "{when}: {formula}");
        assert_eq!(book.input(SHEET, cell), format!("={formula}"), "{when}");
    }
}

fn check_plain(book: &Workbook, when: &str) {
    for (index, (formula, _, value)) in (0..).zip(FORMULAS) {
        let text = book.cell(SHEET, formula_cell(index)).text;
        assert_eq!(text, *value, "{when}: {formula}");
    }
}

fn in_file(formula: &str) -> String {
    let named = ["MAXIFS(", "MINIFS("]
        .iter()
        .fold(formula.to_string(), |text, name| {
            text.replace(name, &format!("_xlfn.{name}"))
        });
    format!("={named}")
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn sheet_xml(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn typed_formulas_keep_their_value_when_reopened() {
    let mut book = Workbook::new_empty().unwrap();
    enter_data(&mut book);
    for (index, (formula, _)) in (0..).zip(typed_formulas()) {
        book.set_input(SHEET, formula_cell(index), &format!("={formula}"))
            .unwrap();
    }
    check_typed(&book, "typed");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    for reader in READERS {
        let mut opened = open(&path, reader);
        check_typed(&opened, "opened");
        recalculate(&mut opened);
        check_typed(&opened, "opened and recalculated");
    }
}

#[test]
fn plain_formulas_keep_their_value_when_saved() {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (index, (formula, ..)) in (0..).zip(FORMULAS) {
        let formula = Formula::new(in_file(formula)).set_result("0");
        sheet
            .write_formula(FORMULA_ROW, FIRST_COLUMN + index, formula)
            .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    let saved = dir.path().join("saved.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let mut book = open(&path, reader);
        enter_data(&mut book);
        check_plain(&book, "opened");
        std::fs::write(&saved, book.to_xlsx().unwrap()).unwrap();
        assert!(!sheet_xml(&saved).contains("SINGLE"));
        let mut again = open(&saved, reader);
        recalculate(&mut again);
        check_plain(&again, "saved and opened");
    }
}

// Start names one cell: neither the formula of the file nor the one typed is an array formula.
#[test]
fn a_criterion_made_with_a_name_stays_a_plain_formula() {
    const FORMULA: &str = "=COUNTIFS(A:A,\">=\"&Start)";
    let mut source = Source::new();
    source.define_name("Start", "=Sheet1!$C$2").unwrap();
    let sheet = source.add_worksheet();
    let formula = Formula::new(FORMULA).set_result("0");
    sheet
        .write_formula(FORMULA_ROW, FIRST_COLUMN, formula)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("name.xlsx");
    let saved = dir.path().join("saved.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let mut book = open(&path, reader);
        enter_data(&mut book);
        book.set_input(SHEET, formula_cell(1), FORMULA).unwrap();
        std::fs::write(&saved, book.to_xlsx().unwrap()).unwrap();
        assert!(!sheet_xml(&saved).contains("t=\"array\""));
        let again = open(&saved, reader);
        for book in [&book, &again] {
            for index in 0..2 {
                assert_eq!(book.input(SHEET, formula_cell(index)), FORMULA);
                assert_eq!(book.cell(SHEET, formula_cell(index)).text, "3");
            }
        }
    }
}
