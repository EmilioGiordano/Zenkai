// A formula that takes whole ranges where a plain formula takes one cell is saved as a dynamic
// array, as Excel saves it, so it gives the same value when the file is opened again.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::IronCalc, XlsxReader::Fast];

const VALUES: [(&str, &str); 6] = [
    ("A1", "1"),
    ("A2", "-2"),
    ("A3", "3"),
    ("B1", "10"),
    ("B2", "20"),
    ("B3", "30"),
];

// Cell, formula typed and value. Excel 2021 saves the first as
// `<c cm="1"><f t="array" ref="E9">SUM(ABS(A1:A3))</f>`.
const DYNAMIC: [(&str, &str, &str); 5] = [
    ("D1", "=SUM(ABS(A1:A3))", "6"),
    ("D2", "=MAX(ABS(A1:A3))", "3"),
    ("D3", "=SUM(A1:A3*B1:B3)", "60"),
    ("D4", "=SUM((A1:A3>0)*B1:B3)", "40"),
    ("D5", "=INDEX(B1:B3,MATCH(1,(A1:A3<0)*1,0))", "20"),
];

const PLAIN: [(&str, &str, &str); 8] = [
    ("E1", "=SUM(A1:A3)", "2"),
    ("E2", "=VLOOKUP(A1,A:B,2,0)", "10"),
    ("E3", "=INDEX(B1:B3,2)", "20"),
    ("E4", "=SUMPRODUCT(ABS(A1:A3))", "6"),
    ("F1", "=SUM(ABS(@A1:A3))", "1"),
    ("F2", "=IF(A1>0,B1,B2)", "10"),
    ("F3", "=SUMPRODUCT(IF(@A1:A3>0,B1:B3,0))", "60"),
    ("F4", "=ABS(A2)", "2"),
];

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn typed() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, value) in VALUES {
        book.set_input(SHEET, at(cell), value).unwrap();
    }
    for (cell, formula, _) in DYNAMIC.iter().chain(&PLAIN) {
        book.set_input(SHEET, at(cell), formula).unwrap();
    }
    book
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

// The opening tag of `cell` and that of its formula, as saved.
fn saved_tags(path: &Path, cell: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let element = &xml[xml.find(&format!("<c r=\"{cell}\"")).unwrap()..];
    let formula = element.find("<f").unwrap();
    element[..formula + element[formula..].find('>').unwrap() + 1].to_string()
}

fn assert_saved_as_dynamic(path: &Path, cell: &str) {
    let tags = saved_tags(path, cell);
    assert!(tags.contains("cm=\"1\""), "{cell}: {tags}");
    assert!(tags.contains("t=\"array\""), "{cell}: {tags}");
    assert!(tags.contains(&format!("ref=\"{cell}")), "{cell}: {tags}");
}

fn assert_shown(book: &Workbook) {
    for (cell, formula, value) in DYNAMIC.iter().chain(&PLAIN) {
        assert_eq!(book.input(SHEET, at(cell)), *formula, "{cell}");
        assert_eq!(book.cell(SHEET, at(cell)).text, *value, "{cell} {formula}");
    }
}

// Whether each cell still shows what it does here once the workbook is saved in `dir` and opened.
// The saved file becomes the one the workbook is based on, so `dir` must outlive the workbook.
fn assert_same_when_reopened(book: &Workbook, dir: &Path, cells: &[&str]) {
    let path = dir.join("saved.xlsx");
    save(book, &path);
    for reader in READERS {
        let reopened = open(&path, reader);
        for cell in cells {
            let shown = |book: &Workbook| {
                let pos = at(cell);
                (book.input(SHEET, pos), book.cell(SHEET, pos).text)
            };
            assert_eq!(shown(&reopened), shown(book), "{cell}");
        }
    }
}

#[test]
fn typed_formulas_give_the_same_text_and_value_when_the_file_is_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.xlsx");
    let book = typed();
    assert_shown(&book);
    save(&book, &path);
    for reader in READERS {
        let reopened = open(&path, reader);
        assert_shown(&reopened);
        let again = dir.path().join("again.xlsx");
        save(&reopened, &again);
        for (cell, ..) in DYNAMIC {
            assert_saved_as_dynamic(&again, cell);
        }
    }
}

#[test]
fn only_a_formula_that_would_change_is_saved_as_an_array() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.xlsx");
    save(&typed(), &path);
    for (cell, ..) in DYNAMIC {
        assert_saved_as_dynamic(&path, cell);
    }
    for (cell, ..) in PLAIN {
        let tags = saved_tags(&path, cell);
        assert!(!tags.contains("array"), "{cell}: {tags}");
        assert!(!tags.contains("cm="), "{cell}: {tags}");
    }
}

#[test]
fn filling_down_keeps_each_formula_and_undoes() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = typed();
    book.set_input(SHEET, at("H1"), "=SUM(ABS(A$1:A1))")
        .unwrap();
    book.fill(SHEET, range("H1:H3"), true).unwrap();
    let shown = |book: &Workbook| ["H1", "H2", "H3"].map(|cell| book.cell(SHEET, at(cell)).text);
    assert_eq!(shown(&book), ["1", "3", "6"]);
    assert_eq!(book.input(SHEET, at("H3")), "=SUM(ABS(A$1:A3))");
    assert_same_when_reopened(&book, dir.path(), &["H1", "H2", "H3"]);
    book.undo().unwrap();
    assert_eq!(shown(&book), ["1", "", ""]);
    book.redo().unwrap();
    assert_eq!(shown(&book), ["1", "3", "6"]);
    assert_same_when_reopened(&book, dir.path(), &["H1", "H2", "H3"]);
}

#[test]
fn entering_in_a_selection_and_pasting_keep_each_formula() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = typed();
    book.fill_with(SHEET, at("H1"), "=SUM(ABS(A1:B1))", range("H1:H3"))
        .unwrap();
    let copied = book.copy(SHEET, range("H1:H3")).unwrap();
    book.paste(SHEET, at("J1"), &copied, false).unwrap();
    assert_eq!(book.input(SHEET, at("J2")), "=SUM(ABS(C2:D2))");
    let cut = book.copy(SHEET, range("D1:D1")).unwrap();
    book.paste(SHEET, at("L1"), &cut, true).unwrap();
    assert_eq!(book.input(SHEET, at("L1")), "=SUM(ABS(A1:A3))");
    assert_eq!(book.cell(SHEET, at("L1")).text, "6");
    let cells = ["H1", "H2", "H3", "J1", "J2", "J3", "L1"];
    assert_same_when_reopened(&book, dir.path(), &cells);
    for _ in 0..3 {
        book.undo().unwrap();
    }
    assert_shown(&book);
    assert_same_when_reopened(&book, dir.path(), &["D1", "D3", "E1", "F1"]);
}

#[test]
fn row_and_column_edits_keep_the_formulas_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = typed();
    book.insert_rows(SHEET, at("A2").row, 1).unwrap();
    book.insert_columns(SHEET, at("A1").col, 1).unwrap();
    assert_eq!(book.input(SHEET, at("E1")), "=SUM(ABS(B1:B4))");
    assert_eq!(book.cell(SHEET, at("E1")).text, "6");
    book.set_input(SHEET, at("B2"), "-5").unwrap();
    assert_eq!(book.cell(SHEET, at("E1")).text, "11");
    assert_same_when_reopened(&book, dir.path(), &["E1", "E3", "E4", "F1", "F5"]);
    for _ in 0..3 {
        book.undo().unwrap();
    }
    assert_shown(&book);
}

#[test]
fn an_edit_recalculates_and_undo_gives_the_value_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.xlsx");
    save(&typed(), &path);
    for reader in READERS {
        let mut book = open(&path, reader);
        book.set_input(SHEET, at("A2"), "-20").unwrap();
        assert_eq!(book.cell(SHEET, at("D1")).text, "24");
        assert_eq!(book.cell(SHEET, at("D2")).text, "20");
        book.undo().unwrap();
        assert_shown(&book);
        book.set_input(SHEET, at("D1"), "7").unwrap();
        assert_eq!(book.cell(SHEET, at("D1")).text, "7");
        book.undo().unwrap();
        assert_shown(&book);
    }
}
