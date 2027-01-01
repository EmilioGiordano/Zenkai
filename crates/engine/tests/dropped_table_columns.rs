// Spec: the column formulas and totals of a table name another table only while the saved file
// holds it. One that a row edit or a save drops is written as the cells it covered, as in the
// formulas of the cells (#968).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, TableFunction, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

mod support;

const DRAWN: SheetId = SheetId(0);
const FIRST_PART: &str = "xl/tables/table1.xml";
const STAY_PART: &str = "xl/tables/table3.xml";

// Drawn holds First over A1:B5 and Second over A10:B13, and Plain holds Stay over A1:B5. First
// and Stay have `formula` for a column and for its total, over cells that hold plain values.
fn opened(path: &Path, formula: &str) -> Workbook {
    let mut source = Source::new();
    let summing = |name: &str| {
        let columns = [
            TableColumn::new().set_header("Item"),
            TableColumn::new()
                .set_header("Share")
                .set_formula(formula)
                .set_total_function(TableFunction::Custom(Formula::new(formula))),
        ];
        Table::new()
            .set_name(name)
            .set_columns(&columns)
            .set_total_row(true)
    };
    let second = ["Kind", "Q2"].map(|header| TableColumn::new().set_header(header));
    let second = Table::new().set_name("Second").set_columns(&second);
    for (sheet, table) in [("Drawn", "First"), ("Plain", "Stay")] {
        let held = source.add_worksheet().set_name(sheet).unwrap();
        held.add_table(0, 0, 4, 1, &summing(table)).unwrap();
        for row in 1..4 {
            held.write_number(row, 0, 1.0).unwrap();
            held.write_number(row, 1, 2.0).unwrap();
        }
        if sheet == "Drawn" {
            held.add_table(9, 0, 12, 1, &second).unwrap();
            for row in 10..13 {
                held.write_string(row, 0, "x").unwrap();
                held.write_number(row, 1, 5.0).unwrap();
            }
        }
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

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

fn save_to(book: &Workbook, path: &Path, target: SaveTarget) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, target).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    save_to(book, path, SaveTarget::Document)
}

fn delete_header_of_second(book: &mut Workbook) {
    book.delete_rows(DRAWN, RowIdx::new(9).unwrap(), 1).unwrap();
}

// The column of the table in `name` and its total both have `formula`.
fn assert_formulas(path: &Path, name: &str, formula: &str) {
    let xml = part(path, name);
    let formula = formula.replace('>', "&gt;");
    for element in ["calculatedColumnFormula", "totalsRowFormula"] {
        let expected = format!("<{element}>{formula}</{element}>");
        assert!(xml.contains(&expected), "{expected} in {xml}");
    }
}

#[test]
fn a_dropped_table_is_written_as_its_cells_in_the_formulas_of_the_others() {
    for (formula, beside, elsewhere) in [
        (
            "SUM(Second[Q2])",
            "SUM($B$10:$B$12)",
            "SUM(Drawn!$B$10:$B$12)",
        ),
        (
            "ROWS(second)+COUNTA(Second[Kind])",
            "ROWS($A$10:$B$12)+COUNTA($A$10:$A$12)",
            "ROWS(Drawn!$A$10:$B$12)+COUNTA(Drawn!$A$10:$A$12)",
        ),
        (
            "IF(SUM(Stay[Item])>1,\"Second[Q2]\",SUM(Second[Q2]))",
            "IF(SUM(Stay[Item])>1,\"Second[Q2]\",SUM($B$10:$B$12))",
            "IF(SUM(Stay[Item])>1,\"Second[Q2]\",SUM(Drawn!$B$10:$B$12))",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path, formula);
        delete_header_of_second(&mut book);
        assert_eq!(save(&book, &path), [Unsupported::Tables], "{formula}");
        assert_formulas(&path, FIRST_PART, beside);
        assert_formulas(&path, STAY_PART, elsewhere);
        assert_eq!(save(&book, &path), [], "{formula}");
        assert_formulas(&path, STAY_PART, elsewhere);
        open_xlsx(&path).unwrap();
    }
}

#[test]
fn an_undo_before_any_save_gives_the_name_of_the_table_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Second[Q2])");
    let in_file = [FIRST_PART, STAY_PART].map(|name| part(&path, name));
    for _ in 0..2 {
        delete_header_of_second(&mut book);
        book.undo().unwrap();
    }
    assert_eq!(save(&book, &path), []);
    assert_eq!(
        [FIRST_PART, STAY_PART].map(|name| part(&path, name)),
        in_file
    );
    book.redo().unwrap();
    save(&book, &path);
    assert_formulas(&path, FIRST_PART, "SUM($B$10:$B$12)");
    assert_formulas(&path, STAY_PART, "SUM(Drawn!$B$10:$B$12)");
}

#[test]
fn a_table_an_undo_brings_back_after_a_save_is_still_written_as_its_cells() {
    for target in [SaveTarget::Document, SaveTarget::Copy] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path, "SUM(Second[Q2])");
        delete_header_of_second(&mut book);
        save(&book, &path);
        book.undo().unwrap();
        let other = dir.path().join("other.xlsx");
        save_to(&book, &other, target);
        assert_formulas(&other, FIRST_PART, "SUM($B$11:$B$13)");
        assert_formulas(&other, STAY_PART, "SUM(Drawn!$B$11:$B$13)");

        // Between the tables: the cells of Second move and its name stays.
        book.insert_rows(DRAWN, RowIdx::new(6).unwrap(), 1).unwrap();
        save_to(&book, &other, target);
        assert_formulas(&other, FIRST_PART, "SUM($B$12:$B$14)");
        assert_formulas(&other, STAY_PART, "SUM(Drawn!$B$12:$B$14)");
    }
}

#[test]
fn the_tables_a_save_leaves_out_are_written_as_their_cells_in_another_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Second[Q2])");
    let header = CellPos::parse_a1("B10").unwrap();
    support::lose_header(&mut book, DRAWN, header);
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    assert_formulas(&path, STAY_PART, "SUM(Drawn!$B$11:$B$13)");
}

#[test]
fn a_dropped_table_whose_rows_are_all_gone_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Second[Q2])*2");
    book.delete_rows(DRAWN, RowIdx::new(9).unwrap(), 4).unwrap();
    save(&book, &path);
    assert_formulas(&path, FIRST_PART, "SUM(#REF!)*2");
    assert_formulas(&path, STAY_PART, "SUM(#REF!)*2");
}

#[test]
fn a_column_the_dropped_table_does_not_have_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Second[Q3])+1");
    delete_header_of_second(&mut book);
    save(&book, &path);
    assert_formulas(&path, FIRST_PART, "SUM(#REF!)+1");
    assert_formulas(&path, STAY_PART, "SUM(#REF!)+1");
}

#[test]
fn a_dropped_table_that_no_formula_names_leaves_the_others_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Stay[Item])&\"Second[Q2]\"");
    let in_file = [FIRST_PART, STAY_PART].map(|name| part(&path, name));
    delete_header_of_second(&mut book);
    save(&book, &path);
    assert_eq!(
        [FIRST_PART, STAY_PART].map(|name| part(&path, name)),
        in_file
    );
}

// Excel writes the long form of a reference to the own table, and other programs the short one.
#[test]
fn a_short_reference_to_the_own_table_stays_beside_the_cells_of_the_dropped_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    opened(&path, "SUM(Second[Q2])");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let held: Vec<(String, String)> = (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            (entry.name().to_string(), text)
        })
        .collect();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in held {
        let text = match name.starts_with("xl/tables/") {
            true => text.replace(">SUM(Second[Q2])<", ">[@Item]*SUM(Second[Q2])<"),
            false => text,
        };
        let options = zip::write::FileOptions::default();
        writer.start_file(name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    delete_header_of_second(&mut book);
    save(&book, &path);
    assert_formulas(&path, FIRST_PART, "[@Item]*SUM($B$10:$B$12)");
    assert_formulas(&path, STAY_PART, "[@Item]*SUM(Drawn!$B$10:$B$12)");
}

#[test]
fn a_variable_with_the_name_of_the_dropped_table_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let formula = "_xlfn.LET(_xlpm.Second,2,_xlpm.Second*3)";
    let mut book = opened(&path, formula);
    delete_header_of_second(&mut book);
    save(&book, &path);
    assert_formulas(&path, FIRST_PART, formula);
    assert_formulas(&path, STAY_PART, formula);
}
