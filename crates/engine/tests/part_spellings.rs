// Spec: open + save without edits leaves the file equivalent. A writer may spell a sheet's
// entry name with other case or with empty, `.` or `..` segments, and keep its
// relationships part under a spelling of its own. The sheet and everything its
// relationships point at must still load, and a save write each part where the package
// keeps it.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Formula, Note, Table, TableColumn, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, CellView, SheetId};

mod support;

const SHEET: &str = "xl/worksheets/sheet1.xml";
const SHEET_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const DATA: SheetId = SheetId(0);
const SUM: SheetId = SheetId(1);

// The entries each package renames, from their plain name.
const SPELLINGS: [&[(&str, &str)]; 3] = [
    &[(SHEET, "xl/Worksheets/Sheet1.xml")],
    &[(SHEET, "xl//worksheets/sheet1.xml")],
    &[
        (SHEET, "xl/./worksheets/sheet1.xml"),
        (
            SHEET_RELS,
            "xl/worksheets/../worksheets/_rels/sheet1.xml.rels",
        ),
    ],
];

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A table on the first sheet, summed from the second, and a note beside it: both reached
// only through the first sheet's relationships.
fn plain(dir: &Path) -> PathBuf {
    table_file(dir, true)
}

fn table_file(dir: &Path, with_note: bool) -> PathBuf {
    let path = dir.join("plain.xlsx");
    let mut book = Source::new();
    let data = book.add_worksheet().set_name("Data").unwrap();
    data.write_string(1, 0, "a").unwrap();
    data.write_number(1, 1, 1.0).unwrap();
    data.write_string(2, 0, "b").unwrap();
    data.write_number(2, 1, 2.0).unwrap();
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new().set_header("Value"),
    ];
    let table = Table::new().set_name("Sales").set_columns(&columns);
    data.add_table(0, 0, 2, 1, &table).unwrap();
    if with_note {
        data.insert_note(0, 3, &Note::new("a note")).unwrap();
    }
    let sum = book.add_worksheet().set_name("Sum").unwrap();
    sum.write_formula(0, 0, Formula::new("=SUM(Sales[Value])").set_result("3"))
        .unwrap();
    book.save(&path).unwrap();
    path
}

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().to_string(), content)
        })
        .collect()
}

fn names(path: &Path) -> BTreeSet<String> {
    entries(&std::fs::read(path).unwrap())
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

fn spelled(plain: &Path, index: usize) -> PathBuf {
    let mut parts = entries(&std::fs::read(plain).unwrap());
    for (from, to) in SPELLINGS[index] {
        parts.iter_mut().find(|(name, _)| name == from).unwrap().0 = to.to_string();
    }
    let path = plain.with_file_name(format!("spelled{index}.xlsx"));
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in &parts {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    std::fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    path
}

fn cells(book: &Workbook) -> Vec<CellView> {
    let data = ["A1", "B1", "A2", "B2", "B3"].map(|a1| book.cell(DATA, pos(a1)));
    [data.to_vec(), vec![book.cell(SUM, pos("A1"))]].concat()
}

// The sum follows an edit only when the table it names was loaded.
fn summed_after_an_edit(mut book: Workbook) -> String {
    book.set_input(DATA, pos("B2"), "10").unwrap();
    book.cell(SUM, pos("A1")).text
}

#[test]
fn a_sheet_spelled_another_way_opens_with_its_table_and_notes() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    for index in 0..SPELLINGS.len() {
        let spelled = spelled(&plain, index);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let twin = open_xlsx_with(&plain, reader).unwrap();
            let opened = open_xlsx_with(&spelled, reader).unwrap();
            assert_eq!(opened.fallback, None, "{index} {reader:?}");
            assert_eq!(opened.unsupported, twin.unsupported, "{index} {reader:?}");
            assert_eq!(
                cells(&opened.workbook),
                cells(&twin.workbook),
                "{index} {reader:?}"
            );
            assert_eq!(
                summed_after_an_edit(opened.workbook),
                "12",
                "{index} {reader:?}"
            );
        }
    }
}

#[test]
fn a_sheet_spelled_another_way_is_saved_where_the_package_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    for index in 0..SPELLINGS.len() {
        let spelled = spelled(&plain, index);
        for edit in [None, Some("10")] {
            let opened = open_xlsx(&spelled).unwrap();
            assert_eq!(opened.fallback, None, "{index}");
            let mut book = opened.workbook;
            if let Some(input) = edit {
                book.set_input(DATA, pos("B2"), input).unwrap();
            }
            let expected = cells(&book);
            let target = dir.path().join(format!("saved{index}.xlsx"));
            let snapshot = book.save_snapshot(&target, SaveTarget::Document).unwrap();
            assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
            save_xlsx(snapshot).unwrap();
            assert_eq!(names(&target), names(&spelled), "{index} {edit:?}");
            let reopened = open_xlsx(&target).unwrap();
            assert_eq!(reopened.fallback, None, "{index} {edit:?}");
            assert_eq!(cells(&reopened.workbook), expected, "{index} {edit:?}");
        }
    }
}

// A formula in a header writes the sheet whole without its table; what pointed at the table must
// leave too, under whatever spelling the package keeps it. Only a note needs the part again.
#[test]
fn a_sheet_written_whole_leaves_no_relationship_to_its_table_behind() {
    for with_note in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let plain = table_file(dir.path(), with_note);
        for index in 0..SPELLINGS.len() {
            let case = format!("{index}, note {with_note}");
            let spelled = spelled(&plain, index);
            let mut book = open_xlsx(&spelled).unwrap().workbook;
            let notes = usize::from(with_note);
            assert_eq!(book.cell_notes(DATA).unwrap().len(), notes, "{case}");
            support::lose_header(&mut book, DATA, pos("A1"));
            let target = dir.path().join(format!("renamed{index}.xlsx"));
            let snapshot = book.save_snapshot(&target, SaveTarget::Document).unwrap();
            assert!(
                !snapshot.dropped().contains(&Unsupported::Comments),
                "{case}"
            );
            save_xlsx(snapshot).unwrap();
            let left: Vec<String> = entries(&std::fs::read(&target).unwrap())
                .into_iter()
                .filter(|(name, _)| name.to_ascii_lowercase().ends_with("_rels/sheet1.xml.rels"))
                .map(|(_, content)| String::from_utf8(content).unwrap())
                .collect();
            assert_eq!(left.len(), notes, "{case}: {left:?}");
            assert!(
                left.iter()
                    .all(|links| !links.contains("relationships/table")),
                "{case}: {left:?}"
            );
            let reopened = open_xlsx(&target).unwrap().workbook;
            assert_eq!(reopened.cell(DATA, pos("A1")).text, "#DIV/0!", "{case}");
            assert_eq!(reopened.cell_notes(DATA).unwrap().len(), notes, "{case}");
        }
    }
}
