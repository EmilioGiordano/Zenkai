// Spec: what a save tells and writes after a deletion goes by the sheets of this session: a new
// sheet that takes the number of a deleted one is another sheet, and the file opens next to the
// deleted one, also on a sheet shown since (#892).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Chart, ChartType, Note, Table, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const PLAIN: SheetId = SheetId(0);
const LAST: SheetId = SheetId(1);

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

// Writes the file again with each part as `edit` gives it from its name and its text.
fn edit_parts(path: &Path, edit: impl Fn(String, String) -> (String, String)) {
    let source = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut written = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        let (name, text) = edit(entry.name().to_string(), text);
        written
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        written.write_all(text.as_bytes()).unwrap();
    }
    std::fs::write(path, written.finish().unwrap().into_inner()).unwrap();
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
    book.delete_sheet(LAST).unwrap();
    let added = book.add_sheet().unwrap();
    book.duplicate_sheet(added).unwrap();
    assert_eq!(save(&book, &path), []);
}

#[test]
fn a_copy_made_before_its_sheet_was_deleted_tells_what_it_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.duplicate_sheet(LAST).unwrap();
    book.delete_sheet(LAST).unwrap();
    book.add_sheet().unwrap();
    assert!(save(&book, &path).contains(&Unsupported::Charts));
}

#[test]
fn a_copy_of_the_sheet_an_undo_brought_back_tells_what_it_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.delete_sheet(LAST).unwrap();
    book.undo().unwrap();
    book.duplicate_sheet(LAST).unwrap();
    assert!(save(&book, &path).contains(&Unsupported::Charts));
}

// Listed, the last sheet, holds a table.
fn tabled(path: &Path) -> Workbook {
    let mut source = Source::new();
    let plain = source.add_worksheet().set_name("Plain").unwrap();
    plain.write_number(0, 0, 1.0).unwrap();
    let sheet = source.add_worksheet().set_name("Listed").unwrap();
    for row in 1..4 {
        sheet.write_number(row, 0, f64::from(row)).unwrap();
    }
    sheet.add_table(0, 0, 3, 1, &Table::new()).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

#[test]
fn a_new_sheet_with_the_name_of_the_deleted_one_does_not_lose_what_that_one_held() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (name, open) in [
        ("Charted", charted as fn(&Path) -> Workbook),
        ("Listed", tabled),
    ] {
        let mut book = open(&path);
        book.delete_sheet(LAST).unwrap();
        let added = book.add_sheet().unwrap();
        book.rename_sheet(added, name).unwrap();
        assert_eq!(save(&book, &path), [], "{name}");
        assert_eq!(save(&book, &path), [], "{name} saved again");
    }
}

#[test]
fn a_deletion_done_again_loses_nothing_of_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (name, open) in [
        ("Charted", charted as fn(&Path) -> Workbook),
        ("Listed", tabled),
    ] {
        for saved_between in [false, true] {
            let mut book = open(&path);
            book.delete_sheet(LAST).unwrap();
            if saved_between {
                assert_eq!(save(&book, &path), [], "{name} deleted");
            }
            book.undo().unwrap();
            book.redo().unwrap();
            assert_eq!(names_of(&book), ["Plain"]);
            assert_eq!(save(&book, &path), [], "{name} deleted again");
        }
    }
}

// As .xlsm, which writes every part again.
fn save_whole(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    save(book, &path.with_extension("xlsm"))
}

#[test]
fn a_whole_save_loses_nothing_of_a_deleted_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Plain").unwrap();
    let sheet = source.add_worksheet().set_name("Held").unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values(("Held", 0, 0, 2, 0));
    sheet.insert_chart(4, 1, &chart).unwrap();
    sheet.insert_note(1, 0, &Note::new("a note")).unwrap();
    sheet.set_page_breaks(&[5]).unwrap();
    source.save(&path).unwrap();

    let opened = open_xlsx(&path).unwrap();
    for kind in [
        Unsupported::Charts,
        Unsupported::Images,
        Unsupported::Comments,
    ] {
        assert!(opened.unsupported.contains(&kind), "{kind:?}");
    }
    let mut book = opened.workbook;
    book.delete_sheet(LAST).unwrap();
    assert_eq!(save_whole(&book, &path), []);

    // The first save takes the sheet out of the file, the second one writes everything.
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_sheet(LAST).unwrap();
    assert_eq!(save(&book, &path), []);
    book.add_sheet().unwrap();
    assert_eq!(save_whole(&book, &path), []);
}

fn both_charted(path: &Path) {
    let mut source = Source::new();
    for name in ["Stays", "Goes"] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        let mut chart = Chart::new(ChartType::Column);
        chart.add_series().set_values((name, 0, 0, 2, 0));
        sheet.insert_chart(4, 1, &chart).unwrap();
    }
    source.save(path).unwrap();
}

fn assert_tells_the_charts_that_stay(path: &Path) {
    let mut book = open_xlsx(path).unwrap().workbook;
    book.delete_sheet(LAST).unwrap();
    assert!(save_whole(&book, path).contains(&Unsupported::Charts));
}

#[test]
fn a_whole_save_tells_the_charts_a_sheet_that_stays_loses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    both_charted(&path);
    assert_tells_the_charts_that_stay(&path);
}

#[test]
fn a_whole_save_tells_the_charts_that_stay_when_two_sheets_have_one_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    both_charted(&path);
    edit_parts(&path, |name, text| {
        (name, text.replace("sheetId=\"2\"", "sheetId=\"1\""))
    });
    let sheets = part(&path, "xl/workbook.xml");
    assert_eq!(sheets.matches("sheetId=\"1\"").count(), 2, "{sheets}");
    assert_tells_the_charts_that_stay(&path);
}

#[test]
fn a_whole_save_tells_the_charts_a_chart_sheet_loses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Plain").unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values(("Plain", 0, 0, 2, 0));
    let charted = source.add_worksheet().set_name("Charted").unwrap();
    charted.insert_chart(4, 1, &chart).unwrap();
    let alone = source.add_chartsheet().set_name("Graph").unwrap();
    alone.insert_chart(0, 0, &chart).unwrap();
    source.save(&path).unwrap();
    assert_tells_the_charts_that_stay(&path);

    // Beside the charts, where only what a worksheet shows is expected.
    source.save(&path).unwrap();
    edit_parts(&path, |name, text| {
        let moved = |text: String| text.replace("chartsheets/", "charts/of/");
        (moved(name), moved(text))
    });
    part(&path, "xl/charts/of/sheet1.xml");
    assert_tells_the_charts_that_stay(&path);
}

#[test]
fn a_whole_save_tells_what_a_copy_of_the_deleted_sheet_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.duplicate_sheet(LAST).unwrap();
    book.delete_sheet(LAST).unwrap();
    assert!(save_whole(&book, &path).contains(&Unsupported::Charts));
}

fn place_of(book: &Workbook, name: &str) -> SheetId {
    let mut sheets = book.sheets().into_iter();
    sheets.find(|sheet| sheet.name == name).unwrap().id
}

#[test]
fn a_whole_save_tells_what_a_copy_of_a_copy_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.duplicate_sheet(LAST).unwrap();
    let first = names_of(&book)[2].clone();
    book.duplicate_sheet(place_of(&book, &first)).unwrap();
    book.delete_sheet(place_of(&book, "Charted")).unwrap();
    book.delete_sheet(place_of(&book, &first)).unwrap();
    assert_eq!(names_of(&book).len(), 2);
    assert!(save_whole(&book, &path).contains(&Unsupported::Charts));
}

#[test]
fn a_whole_save_tells_what_a_copy_of_a_sheet_back_since_a_save_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = charted(&path);
    book.delete_sheet(LAST).unwrap();
    assert_eq!(save(&book, &path), []);
    book.undo().unwrap();
    book.duplicate_sheet(place_of(&book, "Charted")).unwrap();
    book.delete_sheet(place_of(&book, "Charted")).unwrap();
    assert_eq!(names_of(&book).len(), 2);
    assert!(save_whole(&book, &path).contains(&Unsupported::Charts));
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
fn the_file_opens_on_the_selected_sheet_when_the_next_one_was_hidden_since() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = listed(&path, &["One", "Two", "Three", "Four"], 1, None);
    book.hide_sheet(SheetId(2)).unwrap();
    book.delete_sheet(SheetId(1)).unwrap();
    book.select_sheet(SheetId(0));
    assert_eq!(save(&book, &path), []);
    assert_eq!(opens_on(&path), "One");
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
