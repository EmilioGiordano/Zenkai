// Spec: COUNTIF, SUMIF and the functions like them take a reference to one cell as a range of one
// cell, typed, edited, undone, and in a plain formula of a file, which is saved as it was.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

// Over A1:A3 holding 1 to 3 and B1:B3 holding 10 to 30. The second value is the one after A1
// becomes 2 and B2 becomes 100.
const FORMULAS: [(&str, &str, &str); 7] = [
    ("COUNTIF(A1,1)", "1", "0"),
    ("SUMIF(A2,2,B2)", "20", "100"),
    ("SUMIF(A1:A3,2,B1)", "20", "110"),
    ("SUMIFS(B2,A2,2)", "20", "100"),
    ("MAXIFS(B2,A2,2)", "20", "100"),
    ("COUNTIF(INDEX(A1:A3,1),1)", "1", "0"),
    ("AVERAGEIF(OFFSET(A1,1,0),2,B2)", "20", "100"),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn check(book: &Workbook, edited: bool, when: &str) {
    for (row, (formula, before, after)) in (1..).zip(FORMULAS) {
        let cell = at(&format!("J{row}"));
        assert_eq!(book.input(SHEET, cell), format!("={formula}"), "{when}");
        let expected = if edited { after } else { before };
        assert_eq!(book.cell(SHEET, cell).text, expected, "{when}: {formula}");
    }
}

fn edit(book: &mut Workbook) {
    book.set_input(SHEET, at("A1"), "2").unwrap();
    book.set_input(SHEET, at("B2"), "100").unwrap();
}

fn typed() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for row in 1..=3 {
        book.set_input(SHEET, at(&format!("A{row}")), &row.to_string())
            .unwrap();
        book.set_input(SHEET, at(&format!("B{row}")), &(row * 10).to_string())
            .unwrap();
    }
    for (row, (formula, _, _)) in (1..).zip(FORMULAS) {
        book.set_input(SHEET, at(&format!("J{row}")), &format!("={formula}"))
            .unwrap();
    }
    book
}

// Excel writes the functions newer than the format with a prefix.
fn in_file(formula: &str) -> String {
    if formula.starts_with("MAXIFS") {
        format!("_xlfn.{formula}")
    } else {
        formula.to_string()
    }
}

fn write_plain_formulas(path: &Path) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3 {
        let number = f64::from(row + 1);
        sheet.write_number(row, 0, number).unwrap();
        sheet.write_number(row, 1, number * 10.0).unwrap();
    }
    for (row, (formula, result, _)) in (0..).zip(FORMULAS) {
        let formula = Formula::new(format!("={}", in_file(formula))).set_result(result);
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
fn typed_formulas_follow_edits_undo_and_redo() {
    let mut book = typed();
    check(&book, false, "typed");
    edit(&mut book);
    check(&book, true, "edited");
    book.undo().unwrap();
    book.undo().unwrap();
    check(&book, false, "undone");
    book.redo().unwrap();
    book.redo().unwrap();
    check(&book, true, "redone");
}

#[test]
fn formulas_are_saved_without_an_at_and_open_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.xlsx");
    write_plain_formulas(&plain);
    let saved = dir.path().join("typed.xlsx");
    std::fs::write(&saved, typed().to_xlsx().unwrap()).unwrap();
    for path in [plain, saved] {
        for reader in READERS {
            let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
            check(&book, false, "opened");
            edit(&mut book);
            check(&book, true, "opened and edited");
            let xml = sheet_xml(&book.to_xlsx().unwrap());
            for (formula, _, _) in FORMULAS {
                let formula = in_file(formula);
                assert!(xml.contains(&format!(">{formula}</f>")), "{formula}");
            }
            assert!(!xml.contains('@'));
            assert!(!xml.contains("SINGLE"));
        }
    }
}
