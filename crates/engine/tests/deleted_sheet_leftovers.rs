// Spec: what a save tells and writes after a deletion goes by the sheets of this session: a new
// sheet that takes the number of a deleted one is another sheet, and the file opens on the sheet
// that is next to the deleted one among those visible now (#892).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Chart, ChartType, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const PLAIN: SheetId = SheetId(0);
const CHARTED: SheetId = SheetId(1);

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn names_of(book: &Workbook) -> Vec<String> {
    book.sheets().into_iter().map(|sheet| sheet.name).collect()
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    assert_eq!(names_of(&open_xlsx(path).unwrap().workbook), names_of(book));
    dropped
}

// Charted, the last sheet, holds a chart of its own cells.
fn charted(path: &Path) -> Workbook {
    let mut source = Source::new();
    let plain = source.add_worksheet().set_name("Plain").unwrap();
    plain.write_number(0, 0, 1.0).unwrap();
    let sheet = source.add_worksheet().set_name("Charted").unwrap();
    sheet.write_number(0, 0, 2.0).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values(("Charted", 0, 0, 2, 0));
    sheet.insert_chart(4, 1, &chart).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

#[test]
fn a_copy_of_a_new_sheet_does_not_lose_what_the_deleted_one_held() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.delete_sheet(CHARTED).unwrap();
    let added = book.add_sheet().unwrap();
    book.duplicate_sheet(added).unwrap();
    assert_eq!(save(&book, &path), []);
}

#[test]
fn a_copy_made_before_its_sheet_was_deleted_tells_what_it_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.duplicate_sheet(CHARTED).unwrap();
    book.delete_sheet(CHARTED).unwrap();
    book.add_sheet().unwrap();
    assert!(save(&book, &path).contains(&Unsupported::Charts));
}

#[test]
fn a_copy_of_the_sheet_an_undo_brought_back_tells_what_it_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.delete_sheet(CHARTED).unwrap();
    book.undo().unwrap();
    book.duplicate_sheet(CHARTED).unwrap();
    assert!(save(&book, &path).contains(&Unsupported::Charts));
}

// The sheets of `names`, open on the one at `active` and with the one at `hidden` out of sight.
fn listed(path: &Path, names: &[&str], active: usize, hidden: Option<usize>) -> Workbook {
    let mut source = Source::new();
    for (index, name) in names.iter().enumerate() {
        let sheet = source.add_worksheet().set_name(*name).unwrap();
        sheet.write_number(0, 0, 1.0).unwrap();
        if index == active {
            sheet.set_active(true);
        }
        if hidden == Some(index) {
            sheet.set_hidden(true);
        }
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn opens_on(path: &Path) -> String {
    let workbook = part(path, "xl/workbook.xml");
    let document = roxmltree::Document::parse(&workbook).unwrap();
    let named = |name: &'static str| {
        document
            .descendants()
            .filter(move |node| node.tag_name().name() == name)
    };
    let view = named("workbookView").next().unwrap();
    let active = view.attribute("activeTab").unwrap_or("0").parse().unwrap();
    let sheet = named("sheet").nth(active).unwrap();
    sheet.attribute("name").unwrap().to_string()
}

#[test]
fn the_file_opens_on_a_sheet_shown_since_when_it_is_next_to_the_deleted_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = listed(&path, &["One", "Two", "Three"], 0, Some(1));
    book.unhide_sheets(&[SheetId(1)]).unwrap();
    book.delete_sheet(SheetId(0)).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(opens_on(&path), "Two");
}

#[test]
fn the_file_does_not_open_away_from_the_deleted_sheet_when_the_next_one_was_hidden_since() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = listed(&path, &["One", "Two", "Three", "Four"], 1, None);
    book.hide_sheet(SheetId(2)).unwrap();
    book.delete_sheet(SheetId(1)).unwrap();
    book.select_sheet(SheetId(0));
    assert_eq!(save(&book, &path), []);
    assert_eq!(opens_on(&path), "Four");
}

#[test]
fn a_file_that_loses_all_its_sheets_is_written_with_the_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = listed(&path, &["One", "Two"], 0, None);
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "New").unwrap();
    let cell = CellPos::parse_a1("A1").unwrap();
    book.set_input(added, cell, "kept").unwrap();
    book.delete_sheet(SheetId(1)).unwrap();
    book.delete_sheet(PLAIN).unwrap();
    assert_eq!(save(&book, &path), []);
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(names_of(&reopened), ["New"]);
    assert_eq!(reopened.input(PLAIN, cell), "kept");
}
