// Spec: a save gives the same parts in the same order, or refuses the same, whether it reads the old
// part of a sheet it writes whole before the new one or meanwhile.
use std::io::{Cursor, Read};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{
    Chart, ChartType, DataValidation, Formula, Note, Sparkline, Table, Workbook as Source,
};
use zenkai_types::{CellPos, SheetId};
use zenkai_xlsx_reader::Written;

use super::tests::edit_part;
use super::{Plan, SaveTarget, save_xlsx, write_plan};
use crate::file::open_xlsx;
use crate::old_parts::no_threads;
use crate::save_patch::{PatchPlan, Refused};
use crate::workbook::{Engine, Workbook};

const NAMES: [&str; 3] = ["Data", "Plots", "Q&A's"];
const NEW_NAMES: [&str; 3] = ["Sales", "R&D <'x'>", "A1"];
const BEFORE: u64 = u64::MAX;
const MEANWHILE: u64 = 0;

#[derive(Clone, Debug)]
struct Look {
    rows: u32,
    has_values: bool,
    has_table: bool,
    has_note: bool,
    has_chart: bool,
    has_list: bool,
    has_sparkline: bool,
    has_link: bool,
}

fn looks() -> impl Strategy<Value = Look> {
    (1..80u32, any::<[bool; 7]>()).prop_map(|(rows, has)| Look {
        rows,
        has_values: has[0],
        has_table: has[1],
        has_note: has[2],
        has_chart: has[3],
        has_list: has[4],
        has_sparkline: has[5],
        has_link: has[6],
    })
}

// Every sheet reads the next one, and the last reads the first.
fn write_source(path: &Path, looks: &[Look; 3]) {
    let mut source = Source::new();
    for (index, look) in looks.iter().enumerate() {
        let read = NAMES[(index + 1) % NAMES.len()];
        let quoted = format!("'{}'", read.replace('\'', "''"));
        let sheet = source.add_worksheet().set_name(NAMES[index]).unwrap();
        sheet.write_number(0, 0, 4.0).unwrap();
        let value = if look.has_values { "8" } else { "" };
        for row in 1..look.rows {
            let formula = Formula::new(format!("={quoted}!$A$1*2")).set_result(value);
            sheet.write_formula(row, 0, formula).unwrap();
        }
        if look.has_table {
            let table = Table::new().set_name(format!("Table{index}"));
            sheet.add_table(2, 3, 5, 4, &table).unwrap();
        }
        if look.has_note {
            sheet.insert_note(1, 6, &Note::new("a note")).unwrap();
        }
        if look.has_chart {
            let mut chart = Chart::new(ChartType::Line);
            chart.add_series().set_values((read, 0, 0, 2, 0));
            sheet.insert_chart(8, 6, &chart).unwrap();
        }
        if look.has_list {
            let cells = Formula::new(format!("={quoted}!$A$1:$A$3"));
            let list = DataValidation::new().allow_list_formula(cells);
            sheet.add_data_validation(2, 6, 2, 6, &list).unwrap();
        }
        if look.has_sparkline {
            let line = Sparkline::new().set_range((read, 0, 0, 2, 0));
            sheet.add_sparkline(3, 6, &line).unwrap();
        }
        if look.has_link {
            let link = format!("internal:{quoted}!A1");
            sheet.write_url(4, 6, link.as_str()).unwrap();
        }
    }
    source.save(path).unwrap();
}

struct Save {
    bytes: Vec<u8>,
    outcome: Result<Vec<(String, Written)>, String>,
}

fn save_reading_beside(book: &Workbook, path: &Path, read_beside_from: u64) -> Save {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let Plan::Patch(mut plan) = snapshot.plan else {
        panic!("a renamed sheet of an open file is saved over its parts");
    };
    plan.read_beside_from = read_beside_from;
    let mut out = Cursor::new(Vec::new());
    let outcome = write_plan(Plan::Patch(plan), &mut out, &mut Refused::default())
        .map(|(_, written)| written)
        .map_err(|error| format!("{error:?}"));
    Save {
        bytes: out.into_inner(),
        outcome,
    }
}

// The parts of a saved file in their order, without the time it was saved at.
fn parts(saved: &[u8]) -> Vec<(String, String)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(saved)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut part = archive.by_index(index).unwrap();
            let name = part.name().to_string();
            let mut text = String::new();
            part.read_to_string(&mut text).unwrap();
            if name == "docProps/core.xml" {
                let start = text.find("<dcterms:modified").unwrap();
                let end = text.find("</dcterms:modified>").unwrap();
                text.replace_range(start..end, "");
            }
            (name, text)
        })
        .collect()
}

fn part_that_differs(one: &[u8], other: &[u8]) -> Option<String> {
    let (one, other) = (parts(one), parts(other));
    let names = |parts: &[(String, String)]| -> Vec<String> {
        parts.iter().map(|(name, _)| name.clone()).collect()
    };
    if names(&one) != names(&other) {
        return Some(format!("{:?}\nand\n{:?}", names(&one), names(&other)));
    }
    let mut pairs = one.iter().zip(&other);
    let ((name, one), (_, other)) = pairs.find(|(one, other)| one != other)?;
    Some(format!("{name}:\n{one}\nand\n{other}"))
}

fn plain(rows: u32) -> Look {
    Look {
        rows,
        has_values: false,
        has_table: false,
        has_note: false,
        has_chart: false,
        has_list: false,
        has_sparkline: false,
        has_link: false,
    }
}

const READER: &str = "xl/worksheets/sheet3.xml";

fn names_the_reader(bytes: &[u8]) -> bool {
    bytes
        .windows(READER.len())
        .any(|window| window == READER.as_bytes())
}

// The namespace is one place of the part no save can follow a renamed sheet to.
fn write_source_that_cannot_follow_a_rename(path: &Path) {
    write_source(path, &[plain(1), plain(1), plain(40)]);
    edit_part(path, READER, |part| {
        part.replacen("<worksheet ", "<worksheet xmlns:z=\"Data!$A$1\" ", 1)
    });
}

#[test]
fn a_sheet_that_cannot_follow_a_rename_is_refused_while_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write_source_that_cannot_follow_a_rename(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(SheetId(0), "Sales").unwrap();

    let before = save_reading_beside(&book, &path, BEFORE);
    let meanwhile = save_reading_beside(&book, &path, MEANWHILE);
    let refusal = before.outcome.unwrap_err();
    assert!(refusal.contains("SheetListNotCopied"), "{refusal}");
    assert_eq!(meanwhile.outcome, Err(refusal));
    assert!(!names_the_reader(&before.bytes));
    assert!(names_the_reader(&meanwhile.bytes));
}

#[test]
fn without_room_for_a_thread_the_old_sheet_is_looked_through_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for is_refused in [false, true] {
        match is_refused {
            true => write_source_that_cannot_follow_a_rename(&path),
            false => write_source(&path, &[plain(1), plain(1), plain(40)]),
        }
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.rename_sheet(SheetId(0), "Sales").unwrap();
        let before = save_reading_beside(&book, &path, BEFORE);
        let alone = no_threads::with(|| save_reading_beside(&book, &path, MEANWHILE));
        assert_eq!(before.outcome.is_err(), is_refused);
        assert_eq!(alone.outcome, before.outcome);
        match is_refused {
            true => assert!(!names_the_reader(&alone.bytes)),
            false => assert_eq!(part_that_differs(&before.bytes, &alone.bytes), None),
        }
    }
}

// Saves over the file the book was opened from, and gives the error once it is seen that the file
// is as it was and alone in its folder.
fn refused_save_over(path: &Path, book: &Workbook, spoil: impl FnOnce(&mut PatchPlan)) -> String {
    let before = std::fs::read(path).unwrap();
    let mut snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let Plan::Patch(plan) = &mut snapshot.plan else {
        panic!("a renamed sheet of an open file is saved over its parts");
    };
    plan.read_beside_from = MEANWHILE;
    spoil(plan);
    let error = save_xlsx(snapshot).unwrap_err();
    assert!(std::fs::read(path).unwrap() == before, "the file changed");
    let folder = std::fs::read_dir(path.parent().unwrap()).unwrap();
    let files: Vec<_> = folder.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(files, [path]);
    format!("{error:?}")
}

#[test]
fn a_save_refused_while_it_writes_a_sheet_leaves_the_file_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write_source_that_cannot_follow_a_rename(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(SheetId(0), "Sales").unwrap();
    let error = refused_save_over(&path, &book, |_| {});
    assert!(error.contains("SheetListNotCopied"), "{error}");
}

#[test]
fn a_save_that_stops_within_a_sheet_leaves_the_file_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write_source(&path, &[plain(1), plain(1), plain(40)]);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.rename_sheet(SheetId(0), "Sales").unwrap();
    let late = CellPos::parse_a1("J39").unwrap();
    book.set_input(SheetId(2), late, "=1+1").unwrap();
    let error = refused_save_over(&path, &book, PatchPlan::lose_formulas_after_the_first);
    assert!(error.contains("missing formula"), "{error}");

    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    save_xlsx(snapshot).unwrap();
    let saved = open_xlsx(&path).unwrap().workbook;
    assert_eq!(saved.cell(SheetId(2), late).text, "2");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_save_writes_the_same_parts_reading_the_old_sheets_before_or_meanwhile(
        looks in [looks(), looks(), looks()],
        renamed in prop::collection::btree_set(0..NAMES.len(), 1..=NAMES.len()),
        edits in prop::collection::vec((0..3u32, 0..100u32, -9..9i32), 0..4),
        read_beside_from in prop_oneof![Just(MEANWHILE), 0..8_000u64],
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write_source(&path, &looks);
        let mut book = open_xlsx(&path).unwrap().workbook;
        for &index in &renamed {
            book.rename_sheet(SheetId(index as u32), NEW_NAMES[index]).unwrap();
        }
        for (sheet, row, number) in edits {
            let cell = CellPos::parse_a1(&format!("J{}", row + 1)).unwrap();
            book.set_input(SheetId(sheet), cell, &number.to_string()).unwrap();
        }

        let before = save_reading_beside(&book, &path, BEFORE);
        let meanwhile = save_reading_beside(&book, &path, read_beside_from);
        prop_assert!(before.outcome.is_ok(), "{:?}", before.outcome);
        prop_assert_eq!(&before.outcome, &meanwhile.outcome);
        prop_assert_eq!(part_that_differs(&before.bytes, &meanwhile.bytes), None);
    }
}
