// Spec: a formula or a defined name that reads a sheet whose name holds a sign, such as `R&D`,
// keeps the quotes around it when it is opened, shown, edited and saved, as Excel writes it.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const READER: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);

const NAMES: [&str; 17] = [
    "R&D",
    "100%",
    "50% off",
    "Item #1",
    "Q#1",
    "a@b",
    "A=B",
    "a<b",
    "a>b",
    "x|y",
    "x~y",
    "x^y",
    "say\"hi\"",
    "a`b",
    "€uro",
    ".hidden",
    "It's",
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn sum_of(sheet: &str) -> String {
    format!("='{}'!A1+1", sheet.replace('\'', "''"))
}

fn opened(sheet: &str, path: &Path) -> Workbook {
    let mut source = Source::new();
    let formula = Formula::new(sum_of(sheet)).set_result("42");
    let reader = source.add_worksheet();
    reader.write_formula(0, 0, formula).unwrap();
    reader
        .write_formula(1, 0, Formula::new("=total").set_result("41"))
        .unwrap();
    let data = source.add_worksheet();
    data.set_name(sheet).unwrap();
    data.write_number(0, 0, 41).unwrap();
    let refers_to = format!("='{}'!$A$1", sheet.replace('\'', "''"));
    source.define_name("total", &refers_to).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn assert_reads(book: &Workbook, sheet: &str, value: i32, when: &str) {
    let text = |cell| book.cell(READER, at(cell)).text;
    assert_eq!(book.input(READER, at("A1")), sum_of(sheet), "{when}");
    assert_eq!(text("A1"), (value + 1).to_string(), "{sheet} {when}");
    assert_eq!(text("A2"), value.to_string(), "the name, {sheet} {when}");
}

#[test]
fn a_sheet_name_with_a_sign_keeps_its_quotes_through_open_edit_and_save() {
    let dir = tempfile::tempdir().unwrap();
    for (index, sheet) in NAMES.into_iter().enumerate() {
        let path = dir.path().join(format!("{index}.xlsx"));
        let mut book = opened(sheet, &path);
        assert_reads(&book, sheet, 41, "opened");
        book.set_input(DATA, at("A1"), "9").unwrap();
        // Typed again from what the formula bar shows, so the sheet is written.
        let shown = book.input(READER, at("A1"));
        book.set_input(READER, at("A1"), &shown).unwrap();
        book.set_input(READER, at("B1"), "new").unwrap();
        assert_reads(&book, sheet, 9, "edited");
        for target in [SaveTarget::Copy, SaveTarget::Document] {
            let saved = dir.path().join(format!("{index}-{target:?}.xlsx"));
            save_xlsx(book.save_snapshot(&saved, target).unwrap()).unwrap();
            let again = open_xlsx(&saved).unwrap().workbook;
            assert_reads(&again, sheet, 9, "saved and opened");
        }
    }
}

#[test]
fn a_sheet_renamed_to_a_name_with_a_sign_is_quoted_in_what_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened("Plain", &dir.path().join("plain.xlsx"));
    // The reader refuses a file with a `!` in a sheet name, so only the rename covers it.
    for sheet in NAMES.into_iter().chain(["hey!"]) {
        book.rename_sheet(DATA, sheet).unwrap();
        assert_reads(&book, sheet, 41, "renamed");
        book.undo().unwrap();
        assert_eq!(book.input(READER, at("A1")), "=Plain!A1+1");
        book.redo().unwrap();
        assert_reads(&book, sheet, 41, "renamed again");
        book.undo().unwrap();
    }
}
