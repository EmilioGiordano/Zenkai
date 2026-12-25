// Spec: deleting a sheet deletes the names that belong to it, print area and titles
// included, as Excel does; a save after it writes the rest, and undo gives them back.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Chart, ChartType, Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, DefinedName, SheetId};

const SUMMARY: SheetId = SheetId(0);
const SALES: SheetId = SheetId(1);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Sales has a name of its own, a print area, print titles and a filter; Summary reads it
// through the workbook name Global.
fn sales_book(path: &Path) -> Workbook {
    let mut source = Source::new();
    let summary = source.add_worksheet().set_name("Summary").unwrap();
    summary
        .write_formula(0, 0, Formula::new("=Global").set_result("10"))
        .unwrap();
    let sales = source.add_worksheet().set_name("Sales").unwrap();
    sales.write_string(0, 0, "Units").unwrap();
    sales.write_number(1, 0, 10).unwrap();
    sales.write_number(2, 0, 20).unwrap();
    sales
        .write_formula(1, 1, Formula::new("=Total*2").set_result("40"))
        .unwrap();
    sales.set_print_area(0, 0, 2, 1).unwrap();
    sales.set_repeat_rows(0, 0).unwrap();
    sales.autofilter(0, 0, 2, 0).unwrap();
    source.define_name("Sales!Total", "=Sales!$A$3").unwrap();
    source.define_name("Global", "=Sales!$A$2").unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn names(book: &Workbook) -> Vec<String> {
    let names = book.defined_names().into_iter();
    names.map(|name| name.name).collect()
}

fn workbook_xml(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/workbook.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

// Autosave and recovery write a `Copy`, Ctrl+S the `Document`.
#[test]
fn a_book_saves_after_deleting_a_sheet_with_names_of_its_own() {
    for target in [SaveTarget::Document, SaveTarget::Copy] {
        let dir = tempfile::tempdir().unwrap();
        let mut book = sales_book(&dir.path().join("sales.xlsx"));
        assert_eq!(names(&book).len(), 4, "{:?}", names(&book));
        book.delete_sheet(SALES).unwrap();
        assert_eq!(names(&book), ["Global"]);
        assert_eq!(book.cell(SUMMARY, pos("A1")).text, "#REF!");

        let saved = dir.path().join("saved.xlsx");
        save(&book, &saved, target);
        let xml = workbook_xml(&saved);
        assert!(!xml.contains("localSheetId"), "{xml}");
        let reopened = open_xlsx(&saved).unwrap().workbook;
        assert_eq!(reopened.sheets().len(), 1);
        assert_eq!(names(&reopened), ["Global"]);
    }
}

#[test]
fn undoing_the_deletion_of_a_sheet_gives_back_its_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = sales_book(&dir.path().join("sales.xlsx"));
    let before: Vec<DefinedName> = book.defined_names();
    let assert_whole = |book: &Workbook| {
        assert_eq!(book.defined_names(), before);
        assert_eq!(book.cell(SUMMARY, pos("A1")).text, "10");
        assert_eq!(book.cell(SALES, pos("B2")).text, "40");
    };
    assert_whole(&book);

    book.delete_sheet(SALES).unwrap();
    book.undo().unwrap();
    assert_whole(&book);
    book.redo().unwrap();
    assert_eq!(names(&book), ["Global"]);
    book.undo().unwrap();
    assert_whole(&book);

    let saved = dir.path().join("saved.xlsx");
    save(&book, &saved, SaveTarget::Document);
    let xml = workbook_xml(&saved);
    assert_eq!(xml.matches("_FilterDatabase").count(), 1, "{xml}");
    assert_whole(&open_xlsx(&saved).unwrap().workbook);
}

// The new sheet takes the id of the deleted one, which had the highest.
#[test]
fn a_new_sheet_does_not_take_the_names_of_a_deleted_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = sales_book(&dir.path().join("sales.xlsx"));
    book.delete_sheet(SALES).unwrap();
    book.add_sheet().unwrap();
    assert_eq!(names(&book), ["Global"]);
    let saved = dir.path().join("saved.xlsx");
    save(&book, &saved, SaveTarget::Document);
    let reopened = open_xlsx(&saved).unwrap().workbook;
    assert_eq!(names(&reopened), ["Global"]);
}

#[test]
fn names_lose_the_tables_of_a_deleted_sheet() {
    let cases = [
        ("Column", "Other[Q]", "#REF!"),
        ("Mixed", "SUM(Sales!$A$2,Other[Q])", "SUM(#REF!,#REF!)"),
        ("Similar", "SUM(Others[Q])", "SUM(Others[Q])"),
        ("Whole", "ROWS(Other)", "ROWS(#REF!)"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tables.xlsx");
    let mut source = Source::new();
    for (sheet, table) in [("Summary", "Others"), ("Sales", "Other")] {
        let held = source.add_worksheet().set_name(sheet).unwrap();
        let columns = [TableColumn::new().set_header("Q")];
        let table = Table::new().set_name(table).set_columns(&columns);
        held.add_table(0, 0, 2, 0, &table).unwrap();
        held.write_number(1, 0, 10).unwrap();
        held.write_number(2, 0, 20).unwrap();
    }
    for (name, formula, _) in cases {
        source.define_name(name, &format!("={formula}")).unwrap();
    }
    source.save(&path).unwrap();
    let expect = |book: &Workbook, target: SaveTarget, is_deleted: bool| {
        let saved = dir.path().join("saved.xlsx");
        save(book, &saved, target);
        let xml = workbook_xml(&saved);
        for (name, before, after) in cases {
            let formula = if is_deleted { after } else { before };
            let written = format!("<definedName name=\"{name}\">{formula}</definedName>");
            assert!(xml.contains(&written), "{written} in {xml}");
        }
    };

    let mut book = open_xlsx(&path).unwrap().workbook;
    let before = book.defined_names();
    for target in [SaveTarget::Copy, SaveTarget::Document] {
        book.delete_sheet(SALES).unwrap();
        for (name, _, after) in cases {
            let held = book.defined_names();
            let held = held.iter().find(|held| held.name == name).unwrap();
            assert_eq!(held.refers_to, after, "{name}");
        }
        expect(&book, SaveTarget::Copy, true);
        book.undo().unwrap();
        assert_eq!(book.defined_names(), before);
        expect(&book, SaveTarget::Copy, false);
        book.redo().unwrap();
        expect(&book, target, true);
        book.undo().unwrap();
    }
    assert_eq!(book.defined_names(), before);
}

// A chart sheet is not opened, so a save that writes every part has no sheet to write a name that
// belongs to it with.
#[test]
fn a_name_on_a_chart_sheet_stays_until_a_save_writes_every_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chart.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet().set_name("Sales").unwrap();
    sheet.write_number(0, 0, 10).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Sales!$A$1:$A$1");
    let chart_sheet = source.add_chartsheet().set_name("Graph").unwrap();
    chart_sheet.insert_chart(0, 0, &chart).unwrap();
    source.define_name("Graph!Total", "=Sales!$A$1").unwrap();
    source.define_name("Global", "=Sales!$A$1").unwrap();
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.add_sheet().unwrap();
    let scoped = book.defined_names().into_iter();
    assert_eq!(scoped.filter(|name| name.scope.is_some()).count(), 0);
    let saved = dir.path().join("saved.xlsx");
    save(&book, &saved, SaveTarget::Document);
    let reopened = open_xlsx(&saved).unwrap().workbook;
    assert_eq!(names(&reopened), ["Global", "Total"]);

    let saved = dir.path().join("saved.xlsm");
    save(&book, &saved, SaveTarget::Document);
    let reopened = open_xlsx(&saved).unwrap().workbook;
    assert_eq!(names(&reopened), ["Global"]);
}
