// The calculation settings of a file (`calcPr` in xl/workbook.xml) stay in it when a save
// writes the whole workbook, with either reader. Zenkai calculates in its own way with any of
// them.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use zenkai_engine::{
    Engine, ReaderComparison, SaveTarget, Workbook, XlsxReader, compare_readers, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const WORKBOOK_PART: &str = "xl/workbook.xml";
const BARE: &str = "<calcPr/>";
// Only a save that copies the part from the file keeps it.
const COPIED: &str = r#"<fileVersion appName="xl"/>"#;

const ITERATIVE: &str =
    r#"<calcPr calcId="191029" iterate="1" iterateCount="250" iterateDelta="1E-4"/>"#;
const ITERATIVE_WRITTEN: &str = r#"<calcPr iterate="1" iterateCount="250" iterateDelta="0.0001"/>"#;

fn part_of(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut part = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    part
}

// A workbook of three sheets whose workbook part holds `calc_pr`.
fn package(calc_pr: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, cell(0), "1").unwrap();
    for _ in 0..2 {
        book.add_sheet().unwrap();
    }
    save(&book, &path, SaveTarget::Document);
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        if entry.is_dir() {
            continue;
        }
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if entry.name() == WORKBOOK_PART {
            let xml = String::from_utf8(body).unwrap();
            assert!(xml.contains(BARE) && xml.contains("<bookViews>"), "{xml}");
            body = xml
                .replacen(BARE, calc_pr, 1)
                .replacen("<bookViews>", &format!("{COPIED}<bookViews>"), 1)
                .into_bytes();
        }
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(&body).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn cell(row: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0))
}

fn file_with(dir: &Path, calc_pr: &str) -> PathBuf {
    let path = dir.join("book.xlsx");
    std::fs::write(&path, package(calc_pr)).unwrap();
    path
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn calc_pr_of(workbook_part: &str) -> &str {
    let start = workbook_part.find("<calcPr").unwrap();
    let length = workbook_part[start..].find("/>").unwrap() + "/>".len();
    &workbook_part[start..start + length]
}

// The `calcPr` of a file the save wrote whole.
fn written_whole(path: &Path) -> String {
    let part = part_of(&std::fs::read(path).unwrap(), WORKBOOK_PART);
    assert!(!part.contains(COPIED), "the save copied the part: {part}");
    calc_pr_of(&part).to_string()
}

// What a save that writes everything makes of `calc_pr`.
fn saved_whole(calc_pr: &str, reader: XlsxReader) -> String {
    let dir = tempfile::tempdir().unwrap();
    let book = open(&file_with(dir.path(), calc_pr), reader);
    // No file of this kind to copy from, so the save writes everything.
    let other_kind = dir.path().join("book.xlsm");
    save(&book, &other_kind, SaveTarget::Document);
    written_whole(&other_kind)
}

#[test]
fn a_whole_save_does_not_turn_iterative_calculation_off() {
    for reader in READERS {
        let written = saved_whole(ITERATIVE, reader);
        assert_eq!(written, ITERATIVE_WRITTEN, "{reader:?}");
        assert_eq!(saved_whole(&written, reader), written, "{reader:?}");
    }
}

#[test]
fn the_settings_of_a_user_are_kept_and_the_state_of_the_last_calculation_is_not() {
    let every = r#"<calcPr calcId="191029" calcMode="manual" fullCalcOnLoad="1" refMode="R1C1" iterate="1" iterateCount="250" iterateDelta="0.5" fullPrecision="0" calcCompleted="0" calcOnSave="0" concurrentCalc="0" concurrentManualCount="4" forceFullCalc="1"/>"#;
    let kept = r#"<calcPr calcMode="manual" fullCalcOnLoad="1" refMode="R1C1" iterate="1" iterateCount="250" iterateDelta="0.5" fullPrecision="0" calcOnSave="0" concurrentCalc="0" concurrentManualCount="4" forceFullCalc="1"/>"#;
    let both = package(every);
    assert!(matches!(compare_readers(&both), ReaderComparison::Same));
    for reader in READERS {
        assert_eq!(saved_whole(every, reader), kept, "{reader:?}");
    }
}

#[test]
fn a_file_without_settings_is_written_as_before() {
    let defaults = r#"<calcPr calcId="191029" calcMode="auto" fullCalcOnLoad="0" refMode="A1" iterate="0" iterateCount="100" iterateDelta="0.001" fullPrecision="1" calcCompleted="1" calcOnSave="1" concurrentCalc="1" forceFullCalc="0"/>"#;
    for calc_pr in ["", BARE, r#"<calcPr calcId="191029"/>"#, defaults] {
        for reader in READERS {
            assert_eq!(saved_whole(calc_pr, reader), BARE, "{calc_pr} {reader:?}");
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.xlsx");
    save(&Workbook::new_empty().unwrap(), &path, SaveTarget::Document);
    assert_eq!(written_whole(&path), BARE);
}

#[test]
fn a_value_outside_the_schema_or_the_limits_of_excel_is_left_out_alone() {
    for value in [
        r#"iterateCount="0""#,
        r#"iterateCount="32768""#,
        r#"iterateCount="-1""#,
        r#"iterateCount="99999999999999999999""#,
        r#"iterateCount="1.5""#,
        r#"iterateDelta="-0.5""#,
        r#"iterateDelta="NaN""#,
        r#"iterateDelta="INF""#,
        r#"iterateDelta="1E+999""#,
        r#"iterateDelta="""#,
        r#"calcMode="Manual""#,
        r#"calcMode="&quot;/&gt;&lt;sheets/&gt;""#,
        r#"refMode="r1c1""#,
        r#"fullCalcOnLoad="yes""#,
        r#"fullPrecision="2""#,
        r#"concurrentManualCount="0""#,
        r#"concurrentManualCount="1025""#,
        r#"unknown="1""#,
    ] {
        for reader in READERS {
            assert_eq!(
                saved_whole(&format!(r#"<calcPr {value} iterate="true"/>"#), reader),
                r#"<calcPr iterate="1"/>"#,
                "{value} {reader:?}"
            );
        }
    }
    let limits = r#"<calcPr iterateCount="32767" iterateDelta="0" concurrentManualCount="1024"/>"#;
    for reader in READERS {
        assert_eq!(saved_whole(limits, reader), limits, "{reader:?}");
    }
}

#[test]
fn a_save_that_copies_the_part_keeps_it_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), ITERATIVE);
    let mut book = open(&path, XlsxReader::Fast);
    book.set_input(SHEET, cell(1), "=A1+1").unwrap();
    save(&book, &path, SaveTarget::Document);
    let part = part_of(&std::fs::read(&path).unwrap(), WORKBOOK_PART);
    assert!(part.contains(COPIED), "{part}");
    assert_eq!(calc_pr_of(&part), ITERATIVE);
}

#[test]
fn a_sheet_renamed_added_or_moved_keeps_the_settings_as_they_were() {
    let edits: [fn(&mut Workbook); 3] = [
        |book| book.rename_sheet(SHEET, "Rates").unwrap(),
        |book| {
            book.add_sheet().unwrap();
        },
        |book| book.move_sheet(SHEET, 2).unwrap(),
    ];
    // The other reader leaves no file to copy from, so the first save writes everything.
    for (reader, kept) in [
        (XlsxReader::Fast, ITERATIVE),
        (XlsxReader::IronCalc, ITERATIVE_WRITTEN),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), ITERATIVE);
        let mut book = open(&path, reader);
        for edit in edits {
            edit(&mut book);
            save(&book, &path, SaveTarget::Document);
            let part = part_of(&std::fs::read(&path).unwrap(), WORKBOOK_PART);
            let is_copied = part.contains(COPIED);
            assert_eq!(is_copied, reader == XlsxReader::Fast, "{part}");
            assert_eq!(calc_pr_of(&part), kept, "{reader:?}");
        }
    }
}

#[test]
fn undo_a_recovery_copy_and_another_kind_of_file_keep_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), ITERATIVE);
    let mut book = open(&path, XlsxReader::Fast);
    book.delete_sheet(SheetId(1)).unwrap();
    // Each file is of another kind than the one before, so every save writes everything.
    let recovery = dir.path().join("recovery.xlsm");
    save(&book, &recovery, SaveTarget::Copy);
    assert_eq!(written_whole(&recovery), ITERATIVE_WRITTEN);

    let recovered = open(&recovery, XlsxReader::Fast);
    let again = dir.path().join("recovered.xlsx");
    save(&recovered, &again, SaveTarget::Document);
    assert_eq!(written_whole(&again), ITERATIVE_WRITTEN);

    book.undo().unwrap();
    let other_kind = dir.path().join("book.xlsm");
    save(&book, &other_kind, SaveTarget::Document);
    assert_eq!(written_whole(&other_kind), ITERATIVE_WRITTEN);
}

#[test]
fn a_workbook_that_left_memory_wakes_with_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), ITERATIVE);
    let mut book = open(&path, XlsxReader::Fast);
    book.delete_sheet(SheetId(1)).unwrap();
    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let woken = Workbook::wake(&dump, &kept).unwrap();
    let other_kind = dir.path().join("woken.xlsm");
    save(&woken, &other_kind, SaveTarget::Document);
    assert_eq!(written_whole(&other_kind), ITERATIVE_WRITTEN);
}
