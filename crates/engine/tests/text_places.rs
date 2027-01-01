// Spec: TEXTBEFORE and TEXTAFTER find their place from both ends of a text, also without case in
// one whose lower case takes other bytes, in a file that opens and in a formula typed in an open
// workbook.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, run_with_engine_stack, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);
const FORMULAS: [(&str, &str, &str); 5] = [
    ("A1", "TEXTAFTER(\"İİİa\",\"İ\",3,1)", "a"),
    ("A2", "TEXTBEFORE(\"ȺȺa\",\"A\",1,1)", "ȺȺ"),
    // From the end, where the delimiter is the start of the text.
    ("A3", "TEXTAFTER(\"aXb\",\"a\",-1)", "Xb"),
    ("A4", "TEXTBEFORE(\"aXb\",\"a\",-1)", ""),
    ("A5", "TEXTAFTER(\"ABxaby\",\"ab\",-2,1)", "xaby"),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn assert_shown(book: &Workbook) {
    for (cell, formula, value) in FORMULAS {
        assert_eq!(book.cell(SHEET, at(cell)).text, value, "{formula}");
    }
}

#[test]
fn a_file_with_them_opens_is_edited_and_opens_again() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("book.xlsx");
        let mut source = Source::new();
        let sheet = source.add_worksheet();
        for (row, (_, formula, value)) in (0..).zip(FORMULAS) {
            let formula = Formula::new(format!("=_xlfn.{formula}")).set_result(value);
            sheet.write_formula(row, 0, formula).unwrap();
        }
        source.save(&path).unwrap();

        let mut book = open(&path, reader);
        assert_shown(&book);
        book.set_input(SHEET, at("B1"), "7").unwrap();
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = open(&path, reader);
        assert_shown(&saved);
        assert_eq!(saved.cell(SHEET, at("B1")).text, "7");
    }
}

#[test]
fn typing_them_leaves_the_workbook_as_any_other_formula_does() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("B1"), "7").unwrap();
    book.set_input(SHEET, at("B2"), "=B1*2").unwrap();
    for (cell, formula, _) in FORMULAS {
        // As the app runs an edit.
        run_with_engine_stack(|| book.set_input(SHEET, at(cell), &format!("={formula}"))).unwrap();
    }
    assert_shown(&book);
    book.set_input(SHEET, at("B1"), "8").unwrap();
    assert_eq!(book.cell(SHEET, at("B2")).text, "16");
    for _ in 0..=FORMULAS.len() {
        book.undo().unwrap();
    }
    assert_eq!(book.cell(SHEET, at("A1")).text, "");
    assert_eq!(book.cell(SHEET, at("B2")).text, "14");
}
