// Spec: a name that reads a table keeps its text in the saved file while the file holds the table,
// and is written as the cells it reads once it does not: Excel repairs a file with a name that
// reads a table it lacks.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const USES: SheetId = SheetId(1);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// Sheet1 holds Table1 over A2:B5, with Qty 10, 12 and 14, and Sheet2 uses the names.
fn opened(path: &Path) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, qty) in (2..).zip([10.0, 12.0, 14.0]) {
        sheet.write_string(row, 0, "x").unwrap();
        sheet.write_number(row, 1, qty).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new().set_header("Qty"),
    ];
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(1, 0, 4, 1, &table).unwrap();
    let uses = source.add_worksheet();
    for (row, formula) in (0..).zip(["=SUM(quantities)", "=total", "=total*2"]) {
        uses.write_formula(row, 0, Formula::new(formula).set_result("0"))
            .unwrap();
    }
    source.define_name("quantities", "=Table1[Qty]").unwrap();
    source
        .define_name("total", "=SUM(Table1[Qty])+Sheet1!$B$5")
        .unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn shown(book: &Workbook) -> [String; 3] {
    ["A1", "A2", "A3"].map(|cell| book.cell(USES, at(cell)).text)
}

fn part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(name).ok()?;
    part.read_to_string(&mut text).unwrap();
    Some(text)
}

// The formulas of the names of the workbook, in the order the file lists them.
fn saved_names(path: &Path) -> Vec<String> {
    let xml = part(path, "xl/workbook.xml").unwrap();
    xml.split("</definedName>")
        .filter(|name| name.contains("<definedName ") && !name.contains("localSheetId"))
        .map(|name| name.rsplit('>').next().unwrap().to_string())
        .collect()
}

fn holds_table(path: &Path) -> bool {
    part(path, "xl/worksheets/sheet1.xml")
        .unwrap()
        .contains("tablePart ")
}

// Saves, checks what the file holds and that it opens with the values shown.
fn saved(book: &Workbook, path: &Path, target: SaveTarget, table: bool, names: [&str; 2]) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    assert_eq!(holds_table(path), table);
    assert_eq!(saved_names(path), names);
    let reopened = open_xlsx(path).unwrap().workbook;
    assert_eq!(shown(&reopened), shown(book));
}

const AS_WRITTEN: [&str; 2] = ["Table1[Qty]", "SUM(Table1[Qty])+Sheet1!$B$5"];
const TARGETS: [SaveTarget; 2] = [SaveTarget::Document, SaveTarget::Copy];

#[test]
fn a_file_that_keeps_the_table_keeps_the_names() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(&dir.path().join("table.xlsx"));
        assert_eq!(shown(&book), ["36", "50", "100"]);
        book.set_input(DATA, at("B3"), "20").unwrap();
        assert_eq!(shown(&book), ["46", "60", "120"]);
        let path = dir.path().join("saved.xlsx");
        saved(&book, &path, target, true, AS_WRITTEN);

        // The table grows with the row, so its names read the new cell too.
        book.insert_rows(DATA, RowIdx::new(3).unwrap(), 1).unwrap();
        book.set_input(DATA, at("B4"), "1").unwrap();
        assert_eq!(shown(&book), ["47", "61", "122"]);
        let path = dir.path().join("grown.xlsx");
        let names = [AS_WRITTEN[0], "SUM(Table1[Qty])+Sheet1!$B$6"];
        saved(&book, &path, target, true, names);
    }
}

// A header the table does not know makes the save drop it.
#[test]
fn a_save_that_drops_the_table_writes_the_cells_it_covers_now() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(&dir.path().join("table.xlsx"));
        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        book.set_input(DATA, at("B3"), "Renamed").unwrap();
        assert_eq!(shown(&book), ["36", "50", "100"]);
        let path = dir.path().join("saved.xlsx");
        let names = ["Sheet1!$B$4:$B$6", "SUM(Sheet1!$B$4:$B$6)+Sheet1!$B$6"];
        saved(&book, &path, target, false, names);
        assert_eq!(shown(&book), ["36", "50", "100"]);
    }
}

#[test]
fn a_save_that_writes_every_part_writes_the_cells_it_covers_now() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(&dir.path().join("table.xlsx"));
        book.add_sheet().unwrap();
        let path = dir.path().join("saved.xlsx");
        let names = ["Sheet1!$B$3:$B$5", "SUM(Sheet1!$B$3:$B$5)+Sheet1!$B$5"];
        saved(&book, &path, target, false, names);

        // The file has no table by now, and the cells of the one of the workbook move.
        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        let path = dir.path().join("moved.xlsx");
        let names = ["Sheet1!$B$4:$B$6", "SUM(Sheet1!$B$4:$B$6)+Sheet1!$B$6"];
        saved(&book, &path, target, false, names);
        assert_eq!(shown(&book), ["36", "50", "100"]);
    }
}

#[test]
fn the_copy_of_the_sheet_is_saved_with_names_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("table.xlsx"));
    book.duplicate_sheet(DATA).unwrap();
    let path = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let names = ["Sheet1!$B$3:$B$5", "SUM(Sheet1!$B$3:$B$5)+Sheet1!$B$5"];
    assert_eq!(saved_names(&path), names);
    let xml = part(&path, "xl/workbook.xml").unwrap();
    assert!(xml.contains("$B$3:$B$5</definedName>"), "{xml}");
    assert!(!xml.contains("Table1["), "{xml}");

    book.undo().unwrap();
    assert_eq!(shown(&book), ["36", "50", "100"]);
    let path = dir.path().join("undone.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    assert!(!part(&path, "xl/workbook.xml").unwrap().contains("Table1["));
}

#[test]
fn deleting_the_column_a_name_reads_gives_ref_until_undone() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("table.xlsx"));
    book.delete_columns(DATA, at("B1").col, 1).unwrap();
    assert_eq!(shown(&book), ["#REF!"; 3]);
    let path = dir.path().join("deleted.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Copy).unwrap()).unwrap();
    assert_eq!(saved_names(&path), ["#REF!", "SUM(#REF!)+#REF!"]);
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(shown(&reopened), ["#REF!"; 3]);

    book.undo().unwrap();
    assert_eq!(shown(&book), ["36", "50", "100"]);
    let path = dir.path().join("undone.xlsx");
    saved(&book, &path, SaveTarget::Copy, true, AS_WRITTEN);
}
