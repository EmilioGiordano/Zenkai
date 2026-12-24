// A workbook in Excel's 1904 date system (`workbookPr date1904`) opens with the dates Excel
// shows, the same with either reader, keeps them through an edit and a save, and is written
// back in the 1904 system. A workbook in the 1900 system reads and saves as it always did.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use zenkai_engine::find::{Case, Extent, Matcher, Replaced, Scope, replace_all};
use zenkai_engine::{
    DateSystem, Engine, ReaderComparison, SaveTarget, Workbook, XlsxReader, YearlessDates,
    compare_readers, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Language, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const DATE1904: &str = r#"<workbookPr date1904="1"/>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd"/></numFmts><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;

// A1:A4 hold date serials shown as yyyy-mm-dd; A5:A7 formulas over them, with the values a
// 1904 workbook caches.
const SHEET_DATA: &str = r#"<row r="1"><c r="A1" s="1"><v>0</v></c></row><row r="2"><c r="A2" s="1"><v>42369</v></c></row><row r="3"><c r="A3" s="1"><v>59</v></c></row><row r="4"><c r="A4" s="1"><v>-1</v></c></row><row r="5"><c r="A5"><f>YEAR(A2)</f><v>2020</v></c></row><row r="6"><c r="A6" s="1"><f>DATE(2020,1,1)</f><v>42369</v></c></row><row r="7"><c r="A7"><f>A2-A1</f><v>42369</v></c></row>"#;

// What Excel shows for A1:A7 in the 1904 system.
const SHOWN_1904: [&str; 7] = [
    "1904-01-01",
    "2020-01-01",
    "1904-02-29",
    "-1904-01-02",
    "2020",
    "2020-01-01",
    "42369",
];

fn package(workbook_properties: &str) -> Vec<u8> {
    let parts = [
        (
            "[Content_Types].xml".to_string(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string(),
        ),
        (
            "_rels/.rels".to_string(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_string(),
        ),
        (
            "xl/workbook.xml".to_string(),
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{workbook_properties}<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
        ),
        (
            "xl/_rels/workbook.xml.rels".to_string(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_string(),
        ),
        ("xl/styles.xml".to_string(), STYLES.to_string()),
        (
            "xl/worksheets/sheet1.xml".to_string(),
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{SHEET_DATA}</sheetData></worksheet>"#),
        ),
    ];
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in parts {
        zip.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn pos(row: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0))
}

fn written(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

// The text and the number of each of A1 to A(rows).
fn column(book: &Workbook, rows: i64) -> Vec<(String, Option<f64>)> {
    (0..rows)
        .map(|row| {
            let cell = book.cell(SHEET, pos(row));
            (cell.text, cell.number)
        })
        .collect()
}

fn workbook_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = String::new();
    archive
        .by_name("xl/workbook.xml")
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    part
}

fn saved_copy(book: &Workbook, dir: &Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    path
}

#[test]
fn a_1904_workbook_shows_the_dates_excel_shows_with_both_readers() {
    let bytes = package(DATE1904);
    assert!(matches!(compare_readers(&bytes), ReaderComparison::Same));
    let dir = tempfile::tempdir().unwrap();
    let path = written(dir.path(), "mac.xlsx", &bytes);
    let mut columns = Vec::new();
    for reader in READERS {
        let book = open(&path, reader);
        assert_eq!(book.date_system(), DateSystem::Date1904, "{reader:?}");
        let read = column(&book, 7);
        let shown: Vec<&str> = read.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(shown, SHOWN_1904, "{reader:?}");
        assert_eq!(read[1].1, Some(42_369.0), "{reader:?}");
        assert_eq!(read[5].1, Some(42_369.0), "{reader:?}");
        columns.push(read);
    }
    assert_eq!(columns[0], columns[1]);
}

#[test]
fn a_date_typed_into_a_1904_workbook_gets_its_serial_and_survives_a_save() {
    let mut reference = Workbook::new_empty().unwrap();
    reference.set_input(SHEET, pos(0), "3/15/2021").unwrap();
    let serial_1900 = reference.cell(SHEET, pos(0)).number.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = written(dir.path(), "mac.xlsx", &package(DATE1904));
    for (index, reader) in READERS.into_iter().enumerate() {
        let mut book = open(&path, reader);
        book.set_input(SHEET, pos(7), "3/15/2021").unwrap();
        book.set_input(SHEET, pos(8), "=A8+1").unwrap();
        book.set_input(SHEET, pos(9), "12/31/1903").unwrap();
        let typed = book.cell(SHEET, pos(7));
        assert_eq!(typed.number, Some(serial_1900 - 1_462.0), "{reader:?}");
        assert_eq!(book.cell(SHEET, pos(9)).number, None, "{reader:?}");
        let before = column(&book, 10);

        let saved = saved_copy(&book, dir.path(), &format!("saved{index}.xlsx"));
        assert!(workbook_part(&saved).contains(DATE1904), "{reader:?}");
        for again in READERS {
            let reopened = open(&saved, again);
            assert_eq!(reopened.date_system(), DateSystem::Date1904);
            assert_eq!(column(&reopened, 10), before, "{reader:?} then {again:?}");
            let name = format!("again{index}{again:?}.xlsx");
            let resaved = saved_copy(&reopened, dir.path(), &name);
            assert!(workbook_part(&resaved).contains(DATE1904));
            assert_eq!(column(&open(&resaved, again), 10), before);
        }
    }
}

// The time reads as the next midnight, a little above the serial it holds.
#[test]
fn replacing_a_date_with_the_first_of_1904_never_writes_a_negative_serial() {
    let dir = tempfile::tempdir().unwrap();
    let path = written(dir.path(), "mac.xlsx", &package(DATE1904));
    let mut book = open(&path, XlsxReader::Fast);
    book.set_input(SHEET, pos(1), "42368.999996").unwrap();
    let (replaced, result) = replace_all(
        &mut book,
        &Matcher::new("1/1/2020", Case::Ignore, Extent::Part).unwrap(),
        "1/1/1904",
        &Scope::Sheets(vec![SHEET]),
        YearlessDates {
            language: Language::English,
            this_year: 2026,
        },
        &AtomicBool::new(false),
    );
    result.unwrap();
    assert!(matches!(replaced, Replaced::All { cells: 1, .. }));
    assert_eq!(book.cell(SHEET, pos(1)).number, Some(0.0));
}

#[test]
fn dates_and_times_are_edited_in_the_1904_system() {
    let dir = tempfile::tempdir().unwrap();
    let path = written(dir.path(), "mac.xlsx", &package(DATE1904));
    let dates = |language| YearlessDates {
        language,
        this_year: 2026,
    };
    for (value, language, text, edited, expected) in [
        ("0", Language::English, "1/1/1904", "1/3/1904", 2.0),
        (
            "0.4375",
            Language::Spanish,
            "1/1/1904  10:30:00",
            "3/1/1904  10:30:00",
            2.4375,
        ),
        (
            "42369.4375",
            Language::Spanish,
            "1/1/2020  10:30:00",
            "3/1/2020  10:30:00",
            42_371.437_5,
        ),
        ("-1", Language::English, "-1904-01-02", "1/3/1904", 2.0),
    ] {
        let mut book = open(&path, XlsxReader::Fast);
        book.set_input(SHEET, pos(1), value).unwrap();
        assert_eq!(book.edit_text(SHEET, pos(1), language), text);
        book.enter_typed(SHEET, pos(1), text, dates(language))
            .unwrap();
        assert_eq!(book.cell(SHEET, pos(1)).number, value.parse().ok());
        book.enter_typed(SHEET, pos(1), edited, dates(language))
            .unwrap();
        assert_eq!(book.cell(SHEET, pos(1)).number, Some(expected), "{edited}");
    }
}

#[test]
fn a_1900_workbook_reads_and_saves_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = package("");
    assert!(matches!(compare_readers(&bytes), ReaderComparison::Same));
    let path = written(dir.path(), "windows.xlsx", &bytes);
    for reader in READERS {
        let book = open(&path, reader);
        assert_eq!(book.date_system(), DateSystem::Date1900);
        let read = column(&book, 7);
        assert_eq!(read[0].0, "1900-01-00");
        assert_eq!(read[1].0, "2015-12-31");
        assert_eq!(read[2].0, "1900-02-28");
        assert_eq!(read[4].0, "2015");
        assert_eq!(read[5].1, Some(43_831.0));
        let saved = saved_copy(&book, dir.path(), "copy.xlsx");
        assert!(!workbook_part(&saved).contains("date1904"));
        let reopened = open(&saved, reader);
        assert_eq!(reopened.date_system(), DateSystem::Date1900);
        assert_eq!(column(&reopened, 7), read);
    }
}

#[test]
fn a_new_workbook_counts_from_1900() {
    let book = Workbook::new_empty().unwrap();
    assert_eq!(book.date_system(), DateSystem::Date1900);
}

// Reading a date1904 value nobody writes as the 1900 system would shift every date by 1462
// days without a word, so neither reader opens the file.
#[test]
fn a_date1904_value_neither_reader_knows_refuses_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = package(r#"<workbookPr date1904="maybe"/>"#);
    let path = written(dir.path(), "odd.xlsx", &bytes);
    for reader in READERS {
        assert!(open_xlsx_with(&path, reader).is_err(), "{reader:?}");
    }
    for (value, date_system) in [
        ("true", DateSystem::Date1904),
        ("false", DateSystem::Date1900),
        ("0", DateSystem::Date1900),
    ] {
        let bytes = package(&format!(r#"<workbookPr date1904="{value}"/>"#));
        let path = written(dir.path(), &format!("{value}.xlsx"), &bytes);
        for reader in READERS {
            assert_eq!(open(&path, reader).date_system(), date_system, "{value}");
        }
    }
}

// A hibernated workbook leaves memory with its undo history and comes back the same, date
// system included.
#[test]
fn a_1904_workbook_wakes_in_the_1904_system() {
    let dir = tempfile::tempdir().unwrap();
    let path = written(dir.path(), "mac.xlsx", &package(DATE1904));
    let mut book = open(&path, XlsxReader::Fast);
    book.set_input(SHEET, pos(7), "3/15/2021").unwrap();
    let before = column(&book, 8);
    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    let woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(woken.date_system(), DateSystem::Date1904);
    assert_eq!(column(&woken, 8), before);
}
