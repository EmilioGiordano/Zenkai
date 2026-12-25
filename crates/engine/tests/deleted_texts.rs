// A text no cell holds any more does not stay readable inside the file a save writes whole
// (#752), and one that comes back is in the next file.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const FIRST: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn shared_strings(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = archive.by_name("xl/sharedStrings.xml").unwrap();
    let mut text = String::new();
    part.read_to_string(&mut text).unwrap();
    text
}

fn assert_first_column(path: &Path, texts: [&str; 3]) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let read = ["A1", "A2", "A3"].map(|cell| opened.workbook.cell(FIRST, at(cell)).text);
        assert_eq!(read, texts);
    }
}

fn three_texts() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("A1", "SECRETCELL"), ("A2", "kept"), ("A3", "last")] {
        book.set_input(FIRST, at(cell), text).unwrap();
    }
    book
}

#[test]
fn texts_of_deleted_cells_and_sheets_are_not_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = three_texts();
    let deleted = book.add_sheet().unwrap();
    book.set_input(deleted, at("A1"), "SECRETSHEET").unwrap();
    save(&book, &path);
    assert!(shared_strings(&path).contains("SECRETCELL"));

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(FIRST, at("A1"), "").unwrap();
    book.delete_sheet(deleted).unwrap();
    save(&book, &path);
    let strings = shared_strings(&path);
    assert!(!strings.contains("SECRET"), "{strings}");
    assert_first_column(&path, ["", "kept", "last"]);
}

#[test]
fn a_text_brought_back_after_a_save_is_in_the_next_file() {
    let undone = |book: &mut Workbook| {
        book.undo().unwrap();
    };
    let typed_again = |book: &mut Workbook| {
        book.set_input(FIRST, at("A1"), "SECRETCELL").unwrap();
    };
    for bring_back in [undone as fn(&mut Workbook), typed_again] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = three_texts();
        book.set_input(FIRST, at("A1"), "").unwrap();
        save(&book, &path);
        assert_first_column(&path, ["", "kept", "last"]);

        bring_back(&mut book);
        save(&book, &path);
        assert_first_column(&path, ["SECRETCELL", "kept", "last"]);

        // A save that copies the file it just wrote leaves the texts where they are.
        book.set_input(FIRST, at("B1"), "new").unwrap();
        save(&book, &path);
        assert_first_column(&path, ["SECRETCELL", "kept", "last"]);
    }
}

#[test]
fn a_save_that_copies_the_file_keeps_the_places_of_the_texts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = three_texts();
    book.set_input(FIRST, at("A1"), "").unwrap();
    save(&book, &path);
    book.set_input(FIRST, at("A1"), "another").unwrap();
    save(&book, &path);
    assert!(!shared_strings(&path).contains("SECRET"));
    assert_first_column(&path, ["another", "kept", "last"]);

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(FIRST, at("A3"), "SECRETCELL").unwrap();
    save(&book, &path);
    assert_first_column(&path, ["another", "kept", "SECRETCELL"]);
}
