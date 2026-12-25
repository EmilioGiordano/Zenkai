// A flood of conditional formatting rules is read up to a limit for the whole workbook. The
// open and a save that writes a sheet read in part tell of the rest.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::Workbook as Source;
use zenkai_engine::{
    Engine, Opened, SaveTarget, Unsupported, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const LIMIT: usize = 262_144;
const TOLD: &str = "conditional formatting rules past the limit";
const FIRST: SheetId = SheetId(0);
const LAST: SheetId = SheetId(1);

// `First` holds `first` rules and `Last` holds `last`.
fn workbook_with_rules(dir: &Path, first: usize, last: usize) -> PathBuf {
    let plain = dir.join("plain.xlsx");
    let mut book = Source::new();
    for name in ["First", "Last"] {
        let sheet = book.add_worksheet().set_name(name).unwrap();
        sheet.write_number(0, 0, 1.0).unwrap();
    }
    book.save(&plain).unwrap();

    let path = dir.join(format!("{first}-{last}.xlsx"));
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&plain).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut xml = String::new();
        entry.read_to_string(&mut xml).unwrap();
        let rules = match entry.name() {
            "xl/worksheets/sheet1.xml" => first,
            "xl/worksheets/sheet2.xml" => last,
            _ => 0,
        };
        if rules > 0 {
            let rule = r#"<cfRule type="containsErrors" priority="1"/>"#.repeat(rules);
            xml = xml.replace(
                "</sheetData>",
                &format!(
                    r#"</sheetData><conditionalFormatting sqref="A1">{rule}</conditionalFormatting>"#
                ),
            );
        }
        writer
            .start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(xml.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    path
}

fn opened(path: &Path, reader: XlsxReader) -> Opened {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened
}

fn tells(kinds: impl IntoIterator<Item = Unsupported>) -> bool {
    kinds.into_iter().any(|kind| kind.label() == TOLD)
}

fn dropped_when_edited(opened: &mut Opened, sheet: SheetId, path: &Path) -> bool {
    let book = &mut opened.workbook;
    book.set_input(sheet, CellPos::parse_a1("C3").unwrap(), "5")
        .unwrap();
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let told = tells(snapshot.dropped().iter().copied());
    save_xlsx(snapshot).unwrap();
    told
}

#[test]
fn rules_past_the_limit_of_the_workbook_are_told_on_opening_and_when_their_sheet_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook_with_rules(dir.path(), LIMIT, 1);
    assert!(tells(opened(&path, XlsxReader::IronCalc).unsupported));
    let mut opened = opened(&path, XlsxReader::Fast);
    assert!(tells(opened.unsupported.iter().copied()));
    assert!(dropped_when_edited(&mut opened, LAST, &path));
}

#[test]
fn rules_within_the_limit_are_read_and_saved_without_a_word() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook_with_rules(dir.path(), LIMIT - 1, 1);
    let mut opened = opened(&path, XlsxReader::Fast);
    assert!(!tells(opened.unsupported.iter().copied()));
    assert!(!dropped_when_edited(&mut opened, LAST, &path));
}

#[test]
fn a_sheet_read_whole_is_saved_without_a_word_beside_one_read_in_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook_with_rules(dir.path(), 1, LIMIT);
    let mut opened = opened(&path, XlsxReader::Fast);
    assert!(tells(opened.unsupported.iter().copied()));
    assert!(!dropped_when_edited(&mut opened, FIRST, &path));
}

#[test]
fn a_copy_of_a_sheet_read_in_part_tells_of_the_rules_it_lacks() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook_with_rules(dir.path(), LIMIT, 1);
    let mut book = opened(&path, XlsxReader::Fast).workbook;
    book.duplicate_sheet(LAST).unwrap();
    book.delete_sheet(LAST).unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(tells(snapshot.dropped().iter().copied()));
}
