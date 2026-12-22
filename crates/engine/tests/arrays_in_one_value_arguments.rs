// Spec: a function that takes one value answers once per element of an array, and SUBTOTAL,
// SUMIF and the totals read one area per position of an OFFSET, through typing, undo, saving and
// opening again, and in a plain formula of a file, which is saved as it was.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

// Over A1:A6 holding 1 to 6 and B1:B6 holding 10 to 60. The second value is the one after A2
// becomes 7 and B2 becomes 100. A plain formula of a file gives the same.
const TOTALS: &[(&str, &str, &str)] = &[
    ("SUMPRODUCT((MOD(ROW(A1:A6),2)=0)*B1:B6)", "120", "200"),
    ("SUMPRODUCT(MOD(A1:A6,2)*B1:B6)", "90", "190"),
    (
        "SUMPRODUCT(SUBTOTAL(9,OFFSET(B1,ROW(B1:B6)-ROW(B1),0))*(A1:A6>1))",
        "200",
        "280",
    ),
    ("SUMPRODUCT(MAX(OFFSET(B1,ROW(B1:B3),0)))", "40", "100"),
    ("SUMPRODUCT(SUM(OFFSET(B1,ROW(B1:B3),0)))", "90", "170"),
    ("SUMPRODUCT(N(OFFSET(B1,ROW(B1:B3),0)))", "90", "170"),
    ("SUMPRODUCT(LEN(DEC2BIN(+A1:A6)))", "14", "15"),
];

// Each spills down from its first cell.
const SPILLS: &[(&str, &str, [&str; 3])] = &[
    ("D", "=CHAR(A1:A3+64)", ["A", "B", "C"]),
    (
        "E",
        "=EDATE(45000,ROW(1:3)-1)*1",
        ["45000", "45031", "45061"],
    ),
    ("F", "=INDEX(B1:B6,ROW(1:3))", ["10", "20", "30"]),
    (
        "G",
        "=SUBTOTAL(9,OFFSET(B1,0,0,ROW(1:3)))",
        ["10", "30", "60"],
    ),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn text(book: &Workbook, cell: &str) -> String {
    book.cell(SHEET, at(cell)).text
}

fn check_totals(book: &Workbook, edited: bool, when: &str) {
    for (row, (formula, before, after)) in (1..).zip(TOTALS) {
        let expected = if edited { after } else { before };
        assert_eq!(
            text(book, &format!("J{row}")),
            **expected,
            "{when}: {formula}"
        );
    }
}

fn check_spills(book: &Workbook, when: &str) {
    for (column, formula, values) in SPILLS {
        assert_eq!(book.input(SHEET, at(&format!("{column}1"))), *formula);
        for (row, value) in (1..).zip(values) {
            let shown = text(book, &format!("{column}{row}"));
            assert_eq!(shown, *value, "{when}: {formula} row {row}");
        }
    }
}

fn edit(book: &mut Workbook) {
    book.set_input(SHEET, at("A2"), "7").unwrap();
    book.set_input(SHEET, at("B2"), "100").unwrap();
}

fn typed() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for row in 1..=6 {
        book.set_input(SHEET, at(&format!("A{row}")), &row.to_string())
            .unwrap();
        book.set_input(SHEET, at(&format!("B{row}")), &(row * 10).to_string())
            .unwrap();
    }
    for (row, (formula, _, _)) in (1..).zip(TOTALS) {
        book.set_input(SHEET, at(&format!("J{row}")), &format!("={formula}"))
            .unwrap();
    }
    for (column, formula, _) in SPILLS {
        book.set_input(SHEET, at(&format!("{column}1")), formula)
            .unwrap();
    }
    book
}

#[test]
fn typed_formulas_follow_edits_undo_and_redo() {
    let mut book = typed();
    check_totals(&book, false, "typed");
    check_spills(&book, "typed");
    edit(&mut book);
    check_totals(&book, true, "edited");
    assert_eq!(text(&book, "D2"), "G");
    assert_eq!(text(&book, "F2"), "100");
    assert_eq!(text(&book, "G3"), "140");
    book.undo().unwrap();
    book.undo().unwrap();
    check_totals(&book, false, "undone");
    check_spills(&book, "undone");
    book.redo().unwrap();
    book.redo().unwrap();
    check_totals(&book, true, "redone");
}

#[test]
fn typed_formulas_are_the_same_after_saving_and_opening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, typed().to_xlsx().unwrap()).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        check_totals(&book, false, "opened");
        check_spills(&book, "opened");
        edit(&mut book);
        check_totals(&book, true, "opened and edited");
        assert_eq!(text(&book, "D2"), "G");
        assert_eq!(text(&book, "F2"), "100");
    }
}

fn write_plain_formulas(path: &Path) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..6 {
        let number = f64::from(row + 1);
        sheet.write_number(row, 0, number).unwrap();
        sheet.write_number(row, 1, number * 10.0).unwrap();
    }
    for (row, (formula, result, _)) in (0..).zip(TOTALS) {
        let formula = Formula::new(format!("={formula}")).set_result(*result);
        sheet.write_formula(row, 9, formula).unwrap();
    }
    source.save(path).unwrap();
}

fn sheet_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn plain_formulas_of_a_file_read_every_element_and_are_saved_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    write_plain_formulas(&path);
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        for (row, (formula, _, _)) in (1..).zip(TOTALS) {
            assert_eq!(
                book.input(SHEET, at(&format!("J{row}"))),
                format!("={formula}")
            );
        }
        edit(&mut book);
        check_totals(&book, true, "edited");
        let xml = sheet_xml(&book.to_xlsx().unwrap());
        for (formula, _, _) in TOTALS {
            let formula = formula.replace('>', "&gt;");
            assert!(xml.contains(&format!("<f>{formula}</f>")), "{formula}");
        }
        assert!(!xml.contains("SINGLE"));
    }
}
