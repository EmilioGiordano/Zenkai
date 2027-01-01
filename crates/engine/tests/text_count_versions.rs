// Spec: LEN, MID, FIND, SEARCH and REPLACE count an emoji as 2, as Excel does in a workbook of
// Version 1 or that says none, and as 1 when its file says Version 2. Measured in Excel 16.0.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const SHEET: SheetId = SheetId(0);
const WORKBOOK_PART: &str = "xl/workbook.xml";
const TEXT: &str = "a😀b";

// What a formula gives for `TEXT` in A1 in each version.
const TABLE: [(&str, [&str; 2]); 16] = [
    ("=LEN(A1)", ["4", "3"]),
    ("=LEN(LEFT(A1,2))", ["3", "2"]),
    ("=LEN(RIGHT(A1,2))", ["3", "2"]),
    ("=LEN(MID(A1,2,1))", ["1", "1"]),
    ("=MID(A1,3,1)=\"b\"", ["FALSE", "TRUE"]),
    ("=FIND(\"b\",A1)", ["4", "3"]),
    ("=SEARCH(\"b\",A1)", ["4", "3"]),
    ("=SEARCH(\"a?b\",A1)", ["#VALUE!", "#VALUE!"]),
    ("=SEARCH(\"a??b\",A1)", ["1", "1"]),
    ("=REPLACE(A1,2,1,\"x\")=\"axb\"", ["FALSE", "TRUE"]),
    ("=LENB(A1)", ["4", "4"]),
    ("=LENB(LEFTB(A1,2))", ["3", "3"]),
    ("=LEFT(A1,2)", ["a😀", "a😀"]),
    ("=LEFT(A1,2)&RIGHT(A1,2)", ["a😀😀b", "a😀😀b"]),
    // Without an emoji nothing changes.
    ("=LEN(\"aéñ€\")", ["4", "4"]),
    ("=MID(\"aéñ€\",2,2)", ["éñ", "éñ"]),
];

#[derive(Clone, Copy, Debug)]
enum Mark {
    Absent,
    One,
    Two,
}

impl Mark {
    fn text(self) -> String {
        let version = match self {
            Mark::Absent => return String::new(),
            Mark::One => r#"setVersion="1""#,
            Mark::Two => r#"warnBelowVersion="2" setVersion="2""#,
        };
        format!(
            r#"<extLst><ext uri="{{D14903EA-33C4-47F7-8F05-3474C54BE107}}" xmlns:xlwcv="http://schemas.microsoft.com/office/spreadsheetml/2024/workbookCompatibilityVersion"><xlwcv:version {version}/></ext></extLst>"#
        )
    }

    // The mark as a file holds it, whatever is around it.
    fn attributes(self) -> Option<&'static str> {
        match self {
            Mark::Absent => None,
            Mark::One => Some(r#"<xlwcv:version setVersion="1"/>"#),
            Mark::Two => Some(r#"<xlwcv:version warnBelowVersion="2" setVersion="2"/>"#),
        }
    }

    fn column(self) -> usize {
        match self {
            Mark::Absent | Mark::One => 0,
            Mark::Two => 1,
        }
    }
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

fn workbook_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = String::new();
    archive
        .by_name(WORKBOOK_PART)
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    part
}

// A file with `TEXT` in A1 and the mark.
fn write_marked(path: &Path, mark: Mark) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), TEXT).unwrap();
    save(&book, path, SaveTarget::Document);
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        let mut body = String::new();
        entry.read_to_string(&mut body).unwrap();
        if entry.name() == WORKBOOK_PART {
            let end = "</workbook>";
            assert!(body.contains(end));
            body = body.replacen(end, &format!("{}{end}", mark.text()), 1);
        }
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn type_formulas(book: &mut Workbook) {
    for (row, (formula, _)) in (1..).zip(TABLE) {
        book.set_input(SHEET, at(&format!("B{row}")), formula)
            .unwrap();
    }
}

#[track_caller]
fn assert_table(book: &Workbook, mark: Mark, context: &str) {
    for (row, (formula, expected)) in (1..).zip(TABLE) {
        assert_eq!(
            book.cell(SHEET, at(&format!("B{row}"))).text,
            expected[mark.column()],
            "{context} {mark:?} {formula}"
        );
    }
}

// An edit makes every formula be calculated, whatever value the file had for it.
#[track_caller]
fn assert_calculated(book: &mut Workbook, mark: Mark, context: &str) {
    assert_table(book, mark, context);
    book.set_input(SHEET, at("A1"), "other").unwrap();
    assert_eq!(book.cell(SHEET, at("B1")).text, "5", "{context}");
    book.set_input(SHEET, at("A1"), TEXT).unwrap();
    assert_table(book, mark, context);
    book.undo().unwrap();
    book.undo().unwrap();
    assert_table(book, mark, context);
}

#[test]
fn texts_are_counted_as_the_version_of_the_file_says() {
    for reader in READERS {
        for mark in [Mark::Absent, Mark::One, Mark::Two] {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("book.xlsx");
            write_marked(&source, mark);
            let mut book = open(&source, reader);
            type_formulas(&mut book);
            assert_calculated(&mut book, mark, "typed");

            for (name, target) in [
                ("recovery.xlsx", SaveTarget::Copy),
                ("recovery.zkr", SaveTarget::Copy),
                ("book.xlsm", SaveTarget::Copy),
                ("book.xlsx", SaveTarget::Document),
            ] {
                let saved = dir.path().join(name);
                save(&book, &saved, target);
                let part = workbook_part(&saved);
                match mark.attributes() {
                    Some(text) => assert!(part.contains(text), "{name}: {part}"),
                    None => assert!(!part.contains("setVersion"), "{name}: {part}"),
                }
                assert_calculated(&mut open(&saved, reader), mark, name);
            }
        }
    }
}

#[test]
fn a_new_workbook_counts_as_version_1_and_writes_no_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), TEXT).unwrap();
    type_formulas(&mut book);
    assert_calculated(&mut book, Mark::Absent, "new");
    save(&book, &path, SaveTarget::Document);
    assert!(!workbook_part(&path).contains("setVersion"));
    for reader in READERS {
        assert_calculated(&mut open(&path, reader), Mark::Absent, "read again");
    }
}

#[test]
fn a_workbook_that_left_memory_counts_the_same() {
    for mark in [Mark::Absent, Mark::Two] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write_marked(&path, mark);
        let mut book = open(&path, XlsxReader::Fast);
        type_formulas(&mut book);
        let dump = dir.path().join("dump.bin");
        let kept = book.hibernate(&dump).unwrap();
        drop(book);
        let mut woken = Workbook::wake(&dump, &kept).unwrap();
        assert_calculated(&mut woken, mark, "woken");
    }
}

// The file of Excel in the corpus says Version 2.
#[test]
fn a_file_of_excel_with_the_mark_is_followed() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/ironcalc/tests/DynamicArrays.xlsx");
    for reader in READERS {
        let mut book = open_xlsx_with(&source, reader).unwrap().workbook;
        book.set_input(SHEET, at("ZZ1000"), "=LEN(\"😀\")").unwrap();
        assert_eq!(book.cell(SHEET, at("ZZ1000")).text, "1", "{reader:?}");
    }
}
