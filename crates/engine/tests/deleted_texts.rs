// A text no cell holds any more does not stay readable inside the file of the next save with an
// edit (#752), and one that comes back is in the file after it.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const FIRST: SheetId = SheetId(0);
const FIRST_SHEET: &str = "xl/worksheets/sheet1.xml";
const FORMULAS: [&str; 2] = [
    r#"<c r="A1" t="s"><f>BDP(1)</f><v>0</v></c>"#,
    r#"<c r="A1" t="s"><f t="array" ref="A1">BDP(1)</f><v>0</v></c>"#,
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = archive.by_name(name).unwrap();
    let mut text = String::new();
    part.read_to_string(&mut text).unwrap();
    text
}

fn shared_strings(path: &Path) -> String {
    part(path, "xl/sharedStrings.xml")
}

// The first cell of the first sheet becomes a formula Zenkai cannot compute, whose value is
// still the text the cell had.
fn make_first_cell(path: &Path, formula: &str) {
    replace_in(
        path,
        FIRST_SHEET,
        r#"<c r="A1" t="s"><v>0</v></c>"#,
        formula,
    );
}

fn replace_in(path: &Path, part: &str, from: &str, to: &str) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if name == part {
            let text = String::from_utf8(content).unwrap();
            assert!(text.contains(from), "{text}");
            content = text.replace(from, to).into_bytes();
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&content).unwrap();
    }
    drop(archive);
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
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

#[test]
fn a_text_deleted_from_an_opened_file_is_not_in_its_next_save() {
    for (typed, left) in [("", ""), ("another", "another"), ("5", "5")] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        save(&three_texts(), &path);

        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(FIRST, at("A1"), typed).unwrap();
        save(&book, &path);
        let strings = shared_strings(&path);
        assert!(!strings.contains("SECRET"), "{typed}: {strings}");
        assert_first_column(&path, [left, "kept", "last"]);

        book.undo().unwrap();
        save(&book, &path);
        assert_first_column(&path, ["SECRETCELL", "kept", "last"]);
    }
}

// The model has only the letters of these texts: what else the file held comes back with them.
#[test]
fn a_text_brought_back_has_the_fonts_and_readings_the_file_gave_it() {
    let fonts = "<si><r><t>SECRET</t></r><r><rPr><b/></rPr><t>CELL</t></r></si>";
    let readings = r#"<si><t>SECRETCELL</t><rPh sb="0" eb="6"><t>reading</t></rPh></si>"#;
    for item in [fonts, readings] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        save(&three_texts(), &path);
        let plain = "<si><t>SECRETCELL</t></si>";
        replace_in(&path, "xl/sharedStrings.xml", plain, item);

        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(FIRST, at("A1"), "").unwrap();
        save(&book, &path);
        let strings = shared_strings(&path);
        assert!(!strings.contains("SECRET"), "{strings}");
        assert!(!strings.contains("reading"), "{strings}");
        book.set_input(FIRST, at("B1"), "new").unwrap();
        save(&book, &path);

        book.undo().unwrap();
        book.undo().unwrap();
        save(&book, &path);
        let strings = shared_strings(&path);
        assert!(strings.contains(item), "{strings}");
        assert_first_column(&path, ["SECRETCELL", "kept", "last"]);
    }
}

// A list that lacks a text a spill shows is not the one of the file for the next open, which
// then cannot copy its parts.
#[test]
fn a_deleted_text_that_a_spill_shows_is_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    // Not opened again: the file of an opened workbook takes its first spill in a save that writes
    // every part.
    let mut book = three_texts();
    save(&book, &path);
    book.set_input(FIRST, at("A1"), "").unwrap();
    save(&book, &path);
    assert!(!shared_strings(&path).contains("SECRET"));
    book.set_input(FIRST, at("C1"), r#"={"SECRETCELL";"SECRETCELL"}"#)
        .unwrap();
    assert_eq!(book.cell(FIRST, at("C2")).text, "SECRETCELL");
    save(&book, &path);
    let strings = shared_strings(&path);
    assert!(strings.contains("SECRETCELL"), "{strings}");
}

#[test]
fn a_text_another_cell_still_holds_stays_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = three_texts();
    let other = book.add_sheet().unwrap();
    book.set_input(other, at("C7"), "SECRETCELL").unwrap();
    save(&book, &path);

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(FIRST, at("A1"), "").unwrap();
    save(&book, &path);
    assert_first_column(&path, ["", "kept", "last"]);
    let read = open_xlsx(&path).unwrap().workbook;
    assert_eq!(read.cell(other, at("C7")).text, "SECRETCELL");
}

// Its sheet is copied, so its cell still names the text by its number.
#[test]
fn an_edit_in_another_sheet_leaves_the_text_a_copied_formula_names() {
    let computed = r#"<c r="A1" t="s"><f>"SECRET"&amp;"CELL"</f><v>0</v></c>"#;
    let readers = [XlsxReader::Fast, XlsxReader::IronCalc];
    let formulas = [FORMULAS[0], FORMULAS[1], computed];
    for (reader, formula) in readers.into_iter().flat_map(|r| formulas.map(|f| (r, f))) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = three_texts();
        let other = book.add_sheet().unwrap();
        book.set_input(other, at("A1"), "SECRETSHEET").unwrap();
        save(&book, &path);
        make_first_cell(&path, formula);

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(other, at("A1"), "").unwrap();
        save(&book, &path);
        let strings = shared_strings(&path);
        assert!(!strings.contains("SECRETSHEET"), "{strings}");
        let sheet = part(&path, FIRST_SHEET);
        if sheet.contains(r#"<c r="A1" t="s""#) {
            assert!(strings.contains("SECRETCELL"), "{sheet} {strings}");
        } else {
            assert!(sheet.contains("SECRETCELL"), "{sheet}");
        }
    }
}

#[test]
fn a_copy_for_recovery_keeps_the_texts_of_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    save(&three_texts(), &path);

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(FIRST, at("A1"), "").unwrap();
    let copy = dir.path().join("copy.xlsx");
    save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
    assert!(shared_strings(&copy).contains("SECRETCELL"));
    assert_first_column(&copy, ["", "kept", "last"]);
}

#[test]
fn the_text_kept_as_the_value_of_a_formula_is_in_the_file() {
    let readers = [XlsxReader::Fast, XlsxReader::IronCalc];
    for (reader, formula) in readers.into_iter().flat_map(|r| FORMULAS.map(|f| (r, f))) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        save(&three_texts(), &path);
        make_first_cell(&path, formula);

        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let mut book = opened.workbook;
        book.set_input(FIRST, at("B1"), "new").unwrap();
        // Another kind of file makes the save write every part.
        let path = path.with_extension("xlsm");
        save(&book, &path);
        let sheet = part(&path, FIRST_SHEET);
        for kept in [r#" t="s""#, ">BDP(1)</f><v>0</v></c>"] {
            assert!(sheet.contains(kept), "{sheet}");
        }
        let strings = shared_strings(&path);
        assert!(strings.contains("SECRETCELL"), "{strings}");
    }
}

// The sheet with the formula is copied, so its cell still names the text by its number.
#[test]
fn a_deleted_sheet_leaves_the_text_a_copied_formula_names() {
    let computed = r#"<c r="A1" t="s"><f>"SECRET"&amp;"CELL"</f><v>0</v></c>"#;
    let readers = [XlsxReader::Fast, XlsxReader::IronCalc];
    let formulas = [FORMULAS[0], FORMULAS[1], computed];
    for (reader, formula) in readers.into_iter().flat_map(|r| formulas.map(|f| (r, f))) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = three_texts();
        let deleted = book.add_sheet().unwrap();
        book.set_input(deleted, at("A1"), "SECRETSHEET").unwrap();
        save(&book, &path);
        make_first_cell(&path, formula);

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.delete_sheet(deleted).unwrap();
        save(&book, &path);
        let strings = shared_strings(&path);
        assert!(!strings.contains("SECRETSHEET"), "{strings}");
        let sheet = part(&path, FIRST_SHEET);
        if sheet.contains(r#"<c r="A1" t="s""#) {
            assert!(strings.contains("SECRETCELL"), "{sheet} {strings}");
        } else {
            assert!(sheet.contains("SECRETCELL"), "{sheet}");
        }
    }
}
