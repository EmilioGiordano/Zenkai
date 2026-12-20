// Rows inserted into a table take its calculated columns' formulas, as in Excel, through
// the insert the app's Insert rows command calls.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, TableFunction, Workbook as Source};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const YEAR: &str = "=SUM(Table1[[#This Row],[Jan]:[Dec]])";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn row(index: u32) -> RowIdx {
    RowIdx::new(index).unwrap()
}

// Table1 over A1:F5 as Excel saves it: Jan to Dec in A:E, Year in F with the calculated
// column SUM(Table1[@[Jan]:[Dec]]), and a totals row summing Year to 137. The total names
// its table as Excel writes it in the cell.
fn year_book(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (index, jan) in [50.0, 40.0, 47.0].into_iter().enumerate() {
        sheet
            .write_number(u32::try_from(index).unwrap() + 1, 0, jan)
            .unwrap();
    }
    let columns = [
        TableColumn::new()
            .set_header("Jan")
            .set_total_label("Total"),
        TableColumn::new().set_header("Apr"),
        TableColumn::new().set_header("Jul"),
        TableColumn::new().set_header("Oct"),
        TableColumn::new().set_header("Dec"),
        TableColumn::new()
            .set_header("Year")
            .set_formula("SUM(Table1[@[Jan]:[Dec]])")
            .set_total_function(TableFunction::Custom(Formula::new(
                "SUBTOTAL(109,Table1[Year])",
            ))),
    ];
    let table = Table::new()
        .set_name("Table1")
        .set_columns(&columns)
        .set_total_row(true);
    sheet.add_table(0, 0, 4, 5, &table).unwrap();
    book.save(path).unwrap();
}

fn opened(dir: &Path) -> Workbook {
    let path = dir.join("year.xlsx");
    year_book(&path);
    let book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(book.input(SHEET, at("F3")), YEAR);
    assert_eq!(book.cell(SHEET, at("F5")).text, "137");
    book
}

fn zip_text(path: &Path, part: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut xml = String::new();
    archive
        .by_name(part)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn cell_element(path: &Path, cell: &str) -> String {
    let xml = zip_text(path, "xl/worksheets/sheet1.xml");
    let start = xml.find(&format!("<c r=\"{cell}\"")).unwrap();
    xml[start..start + xml[start..].find("</c>").unwrap()].to_string()
}

#[test]
fn a_row_inserted_in_the_body_takes_the_calculated_formula() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());

    book.insert_rows(SHEET, row(2), 1).unwrap();
    assert_eq!(book.input(SHEET, at("F3")), YEAR);
    assert_eq!(book.input(SHEET, at("A3")), "");
    assert_eq!(book.input(SHEET, at("B3")), "");
    assert_eq!(book.input(SHEET, at("F6")), "=SUBTOTAL(109,Table1[Year])");
    book.set_input(SHEET, at("A3"), "100").unwrap();
    assert_eq!(book.cell(SHEET, at("F3")).text, "100");
    assert_eq!(book.cell(SHEET, at("F6")).text, "237");

    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, at("F6")).text, "137");
    // One undo takes back the insert and the formula it wrote.
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("A3")), "40");
    assert_eq!(book.input(SHEET, at("F3")), YEAR);
    assert_eq!(book.input(SHEET, at("A5")), "Total");
    assert_eq!(book.input(SHEET, at("F6")), "");
    assert_eq!(book.cell(SHEET, at("F5")).text, "137");

    book.redo().unwrap();
    assert_eq!(book.input(SHEET, at("A3")), "");
    assert_eq!(book.input(SHEET, at("F3")), YEAR);
    assert_eq!(book.cell(SHEET, at("F3")).text, "0");
    assert_eq!(book.cell(SHEET, at("F6")).text, "137");
    book.redo().unwrap();
    assert_eq!(book.cell(SHEET, at("F3")).text, "100");
    assert_eq!(book.cell(SHEET, at("F6")).text, "237");
}

#[test]
fn the_filled_formula_is_saved_as_excel_writes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    book.insert_rows(SHEET, row(2), 1).unwrap();
    book.set_input(SHEET, at("A3"), "100").unwrap();

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let element = cell_element(&saved, "F3");
    assert!(
        element.contains("<f>SUM(Table1[[#This Row],[Jan]:[Dec]])</f>"),
        "{element}"
    );
    assert!(element.contains("<v>100</v>"), "{element}");
    let table = zip_text(&saved, "xl/tables/table1.xml");
    assert!(table.contains(r#"ref="A1:F6""#), "{table}");

    let reopened = open_xlsx_with(&saved, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(reopened.input(SHEET, at("F3")), YEAR);
    assert_eq!(reopened.cell(SHEET, at("F3")).text, "100");
    assert_eq!(reopened.cell(SHEET, at("F6")).text, "237");
}

// Rows at the totals row join the data body, as in Excel; at the header row they move the
// table, and below the totals row they are outside it.
#[test]
fn only_rows_that_join_the_data_body_are_filled() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());

    book.insert_rows(SHEET, row(4), 2).unwrap();
    assert_eq!(book.input(SHEET, at("F5")), YEAR);
    assert_eq!(book.input(SHEET, at("F6")), YEAR);
    assert_eq!(book.input(SHEET, at("A7")), "Total");
    assert_eq!(book.cell(SHEET, at("F7")).text, "137");
    book.undo().unwrap();

    book.insert_rows(SHEET, row(5), 1).unwrap();
    assert_eq!(book.input(SHEET, at("F6")), "");
    book.undo().unwrap();

    book.insert_rows(SHEET, row(0), 1).unwrap();
    assert_eq!(book.input(SHEET, at("F1")), "");
    assert_eq!(book.input(SHEET, at("F2")), "Year");
    assert_eq!(book.input(SHEET, at("F3")), YEAR);
    assert_eq!(book.cell(SHEET, at("F6")).text, "137");
}

// The app inserts the runs of a multi-area selection from the last to the first, in one
// undo step.
#[test]
fn several_runs_in_one_step_fill_every_new_row_and_undo_together() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());

    book.as_one_undo_step(|book| {
        book.insert_rows(SHEET, row(3), 1)?;
        book.insert_rows(SHEET, row(2), 2)
    })
    .unwrap();
    for cell in ["F3", "F4", "F6"] {
        assert_eq!(book.input(SHEET, at(cell)), YEAR, "{cell}");
        assert_eq!(book.input(SHEET, at(&cell.replace('F', "A"))), "", "{cell}");
    }
    assert_eq!(book.input(SHEET, at("A5")), "40");
    assert_eq!(book.input(SHEET, at("A7")), "47");
    assert_eq!(book.input(SHEET, at("A8")), "Total");
    assert_eq!(book.cell(SHEET, at("F8")).text, "137");

    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("A3")), "40");
    assert_eq!(book.input(SHEET, at("A4")), "47");
    assert_eq!(book.input(SHEET, at("A5")), "Total");
    assert_eq!(book.input(SHEET, at("F6")), "");
    assert_eq!(book.cell(SHEET, at("F5")).text, "137");

    book.redo().unwrap();
    for cell in ["F3", "F4", "F6"] {
        assert_eq!(book.input(SHEET, at(cell)), YEAR, "{cell}");
    }
    assert_eq!(book.cell(SHEET, at("F8")).text, "137");
}

#[test]
fn an_insert_whose_fill_passes_the_budget_is_refused_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());

    let refused = book.insert_rows(SHEET, row(2), 1_000_001);
    assert!(matches!(refused, Err(EngineError::FillTooManyCells)));
    assert_eq!(book.input(SHEET, at("A3")), "40");
    assert_eq!(book.input(SHEET, at("A5")), "Total");
}
