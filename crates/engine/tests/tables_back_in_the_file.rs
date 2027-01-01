// Spec: a table a save left out because a header did not name its column goes back into the file
// with the save after the header does (#1164). One that was deleted does not (#955).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const DATA_PART: &str = "xl/worksheets/sheet1.xml";
const DATA_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const OTHER_PART: &str = "xl/worksheets/sheet2.xml";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn table(name: &str) -> Table {
    let columns = ["Name", "Qty"].map(|header| TableColumn::new().set_header(header));
    Table::new().set_name(name).set_columns(&columns)
}

// Data holds Ventas over A1:B4, with 2, 3 and 4 in Qty, and Compras over A10:B13. Data!E1 and
// Other!A1 sum Qty of Ventas.
fn opened(path: &Path) -> Workbook {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.add_table(0, 0, 3, 1, &table("Ventas")).unwrap();
    data.add_table(9, 0, 12, 1, &table("Compras")).unwrap();
    for (row, value) in [(1, 2.0), (2, 3.0), (3, 4.0)] {
        data.write_string(row, 0, "x").unwrap();
        data.write_number(row, 1, value).unwrap();
    }
    let sum = || Formula::new("=SUM(Ventas[Qty])").set_result("9");
    data.write_formula(0, 4, sum()).unwrap();
    let other = source.add_worksheet().set_name("Other").unwrap();
    other.write_formula(0, 0, sum()).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn try_part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .ok()?
        .read_to_string(&mut text)
        .unwrap();
    Some(text)
}

fn part(path: &Path, name: &str) -> String {
    try_part(path, name).unwrap()
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// Blank headers and rows give no names, so the save leaves the tables of the sheet out.
fn lose_the_table(book: &mut Workbook, path: &Path) {
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
    assert_eq!(save(book, path), [Unsupported::Tables]);
    assert_eq!(try_part(path, DATA_RELS), None);
    for name in [DATA_PART, OTHER_PART] {
        let xml = part(path, name);
        assert!(!xml.contains("Ventas["), "{name}: {xml}");
    }
}

fn assert_both_tables(path: &Path) {
    let rels = part(path, DATA_RELS);
    for target in ["tables/table1.xml", "tables/table2.xml"] {
        assert_eq!(rels.matches(target).count(), 1, "{rels}");
    }
    let data = part(path, DATA_PART);
    assert_eq!(data.matches("<tablePart ").count(), 2, "{data}");
    for name in [DATA_PART, OTHER_PART] {
        let xml = part(path, name);
        assert!(xml.contains("<f>SUM(Ventas[Qty])</f>"), "{name}: {xml}");
    }
    let mut reopened = open_xlsx(path).unwrap().workbook;
    assert_eq!(reopened.input(DATA, at("E1")), "=SUM(Ventas[Qty])");
    assert_eq!(reopened.cell(OTHER, at("A1")).text, "9");
    reopened.set_input(DATA, at("B1"), "Units").unwrap();
    assert_eq!(reopened.input(OTHER, at("A1")), "=SUM(Ventas[Units])");
}

#[test]
fn a_table_goes_back_into_the_file_once_its_headers_name_its_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    lose_the_table(&mut book, &path);
    book.undo().unwrap();
    for _ in 0..2 {
        assert_eq!(save(&book, &path), []);
        assert_both_tables(&path);
    }
    book.redo().unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_both_tables(&path);
}

// Other edits are saved while the file has no table, and more follow once it is back.
#[test]
fn a_table_goes_back_with_what_was_edited_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    lose_the_table(&mut book, &path);
    book.set_input(OTHER, at("D9"), "7").unwrap();
    save(&book, &path);
    assert_eq!(try_part(&path, DATA_RELS), None);
    book.undo().unwrap();
    book.undo().unwrap();
    book.set_input(DATA, at("H1"), "8").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_both_tables(&path);

    book.set_input(DATA, at("B1"), "Units").unwrap();
    assert_eq!(save(&book, &path), []);
    let columns = part(&path, "xl/tables/table1.xml");
    assert!(columns.contains(r#"name="Units""#), "{columns}");
    assert!(part(&path, OTHER_PART).contains("Ventas[Units]"));
}

#[test]
fn a_copy_saved_elsewhere_has_the_table_back_too() {
    for target in [SaveTarget::Document, SaveTarget::Copy] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        lose_the_table(&mut book, &path);
        book.undo().unwrap();
        let other = dir.path().join("other.xlsx");
        let snapshot = book.save_snapshot(&other, target).unwrap();
        assert_eq!(snapshot.dropped(), []);
        save_xlsx(snapshot).unwrap();
        assert_both_tables(&other);
    }
}

// A table the file lost by a deletion does not come back with one it lost by a header (#955).
#[test]
fn a_table_deleted_before_stays_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.delete_rows(DATA, RowIdx::new(9).unwrap(), 1).unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    lose_the_table(&mut book, &path);
    book.undo().unwrap();
    book.undo().unwrap();
    save(&book, &path);
    let rels = part(&path, DATA_RELS);
    assert!(rels.contains("tables/table1.xml"), "{rels}");
    assert!(!rels.contains("tables/table2.xml"), "{rels}");
    let data = part(&path, DATA_PART);
    assert_eq!(data.matches("<tablePart ").count(), 1, "{data}");
    assert!(part(&path, OTHER_PART).contains("<f>SUM(Ventas[Qty])</f>"));
}

// Such a save writes every part, and no table, so it has to tell before it writes.
#[test]
fn a_save_tells_of_the_table_a_name_reads_before_it_loses_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.add_table(0, 0, 3, 1, &table("Ventas")).unwrap();
    source.define_name("sold", "=Ventas[Qty]").unwrap();
    source.save(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();

    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().contains(&Unsupported::Tables));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    save_xlsx(snapshot).unwrap();
    assert_eq!(try_part(&path, "xl/tables/table1.xml"), None);
    let names = part(&path, "xl/workbook.xml");
    assert!(names.contains(">Data!$B$2:$B$4</definedName>"), "{names}");
}
