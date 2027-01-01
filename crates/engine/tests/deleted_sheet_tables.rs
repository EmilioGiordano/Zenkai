// Spec: a deleted sheet and its tables read #REF! in the column formulas of the other tables, as
// in the cells. Undo gives them back, and a save changes nothing else of a table part.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, TableFunction, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const KEEP: SheetId = SheetId(0);
const COSTS: SheetId = SheetId(1);
const GONE: SheetId = SheetId(2);
const STAY_PART: &str = "xl/tables/table1.xml";
const COSTS_PART: &str = "xl/tables/table2.xml";

// The table Stay of the sheet Keep has `formula` for a column and for its total, over cells that
// hold plain values. Costs holds the table Others, and Gone the table Other.
fn opened(path: &Path, formula: &str) -> Workbook {
    let mut source = Source::new();
    let keep = source.add_worksheet().set_name("Keep").unwrap();
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new()
            .set_header("Share")
            .set_formula(formula)
            .set_total_function(TableFunction::Custom(Formula::new(formula))),
    ];
    let stay = Table::new()
        .set_name("Stay")
        .set_columns(&columns)
        .set_total_row(true);
    keep.add_table(0, 0, 3, 1, &stay).unwrap();
    for row in 1..4 {
        keep.write_number(row, 0, 1.0).unwrap();
        keep.write_number(row, 1, 2.0).unwrap();
    }
    for (sheet, table) in [("Costs", "Others"), ("Gone", "Other")] {
        let held = source.add_worksheet().set_name(sheet).unwrap();
        let columns = [TableColumn::new().set_header("Q")];
        let table = Table::new().set_name(table).set_columns(&columns);
        held.add_table(0, 0, 2, 0, &table).unwrap();
        for row in 1..3 {
            held.write_number(row, 0, 5.0).unwrap();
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

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    let snapshot = book.save_snapshot(path, target).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
}

// The table part a save of `book` writes, which leaves the file of the book as it is.
fn copied(book: &Workbook, dir: &Path) -> String {
    let path = dir.join("copy.xlsx");
    save(book, &path, SaveTarget::Copy);
    part(&path, STAY_PART)
}

// `xml` with both formulas of the table changed.
fn with_formulas(xml: &str, from: &str, to: &str) -> String {
    let element = |formula: &str| format!(">{}</", formula.replace('>', "&gt;"));
    assert_eq!(xml.matches(&element(from)).count(), 2, "{from} in {xml}");
    xml.replace(&element(from), &element(to))
}

fn assert_follows(formula: &str, lost: &str) {
    for edited in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path, formula);
        let costs = part(&path, COSTS_PART);
        let expected = with_formulas(&part(&path, STAY_PART), formula, lost);
        if edited {
            let cell = CellPos::parse_a1("A2").unwrap();
            book.set_input(KEEP, cell, "7").unwrap();
        }
        book.delete_sheet(GONE).unwrap();
        save(&book, &path, SaveTarget::Document);
        assert_eq!(part(&path, STAY_PART), expected, "{formula}");
        assert_eq!(part(&path, COSTS_PART), costs, "{formula}");
    }
}

#[test]
fn the_formulas_of_a_table_lose_a_table_of_a_deleted_sheet() {
    for (formula, lost) in [
        ("SUM(Other[Q])", "SUM(#REF!)"),
        ("SUM(Other[[#All],[Q]])", "SUM(#REF!)"),
        ("ROWS(Other[])", "ROWS(#REF!)"),
        ("ROWS(other)*2", "ROWS(#REF!)*2"),
        (
            "IF(SUM(Others[Q])>1,\"Other[Q] or Other\",SUM(Other[Q]))",
            "IF(SUM(Others[Q])>1,\"Other[Q] or Other\",SUM(#REF!))",
        ),
    ] {
        assert_follows(formula, lost);
    }
}

#[test]
fn the_formulas_of_a_table_lose_the_cells_of_a_deleted_sheet() {
    for (formula, lost) in [
        ("Gone!$A$2*2", "#REF!*2"),
        ("SUM(Gone!Other[Q])", "SUM(#REF!)"),
        (
            "SUM(Gone!$A$2:$A$3)+SUM(Other[Q])+Costs!$A$2",
            "SUM(#REF!)+SUM(#REF!)+Costs!$A$2",
        ),
    ] {
        assert_follows(formula, lost);
    }
}

#[test]
fn undo_gives_the_formulas_of_a_table_back_and_redo_takes_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let formula = "SUM(Other[Q])+Costs!$A$2";
    let mut book = opened(&path, formula);
    let in_file = part(&path, STAY_PART);
    let renamed = with_formulas(&in_file, formula, "SUM(Other[Q])+Prices!$A$2");
    let lost = with_formulas(&in_file, formula, "SUM(#REF!)+Prices!$A$2");
    book.rename_sheet(COSTS, "Prices").unwrap();
    assert_eq!(copied(&book, dir.path()), renamed);
    for _ in 0..2 {
        book.delete_sheet(GONE).unwrap();
        assert_eq!(copied(&book, dir.path()), lost);
        book.undo().unwrap();
        assert_eq!(copied(&book, dir.path()), renamed);
        book.redo().unwrap();
        assert_eq!(copied(&book, dir.path()), lost);
        book.undo().unwrap();
    }
    book.undo().unwrap();
    save(&book, &path, SaveTarget::Document);
    assert_eq!(part(&path, STAY_PART), in_file);
}

#[test]
fn undo_of_a_moved_row_and_a_deletion_gives_the_table_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Other[Q])+Costs!$A$2");
    let in_file = part(&path, STAY_PART);
    book.delete_sheet(GONE).unwrap();
    book.insert_rows(COSTS, RowIdx::new(0).unwrap(), 1).unwrap();
    let moved = copied(&book, dir.path());
    assert!(moved.contains(">SUM(#REF!)+Costs!$A$3</"), "{moved}");
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(copied(&book, dir.path()), in_file);
}

#[test]
fn a_new_sheet_with_the_name_of_the_deleted_one_is_not_read_by_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let formula = "Gone!$A$2+SUM(Other[Q])";
    let mut book = opened(&path, formula);
    let lost = with_formulas(&part(&path, STAY_PART), formula, "#REF!+SUM(#REF!)");
    book.delete_sheet(GONE).unwrap();
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "Gone").unwrap();
    save(&book, &path, SaveTarget::Document);
    assert_eq!(part(&path, STAY_PART), lost);
}

#[test]
fn tables_that_name_nothing_deleted_keep_their_parts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, "SUM(Others[Q])&\"Other[Q] of Gone!A1\"");
    let held = [STAY_PART, COSTS_PART].map(|name| part(&path, name));
    book.delete_sheet(GONE).unwrap();
    save(&book, &path, SaveTarget::Document);
    assert_eq!([STAY_PART, COSTS_PART].map(|name| part(&path, name)), held);
}

#[test]
fn a_table_that_reads_a_span_of_sheets_reads_those_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let formula = "SUM(Other[Q])+SUM(Costs:Gone!$A$2)";
    let mut book = opened(&path, formula);
    let in_file = part(&path, STAY_PART);
    let lost = with_formulas(&in_file, formula, "SUM(#REF!)+SUM(Costs!$A$2)");
    book.delete_sheet(GONE).unwrap();
    assert_eq!(copied(&book, dir.path()), lost);
    book.undo().unwrap();
    assert_eq!(copied(&book, dir.path()), in_file);
    book.redo().unwrap();
    save(&book, &path, SaveTarget::Document);
    assert_eq!(part(&path, STAY_PART), lost);
}

#[test]
fn a_table_that_reads_a_span_of_sheets_loses_an_end_that_goes_past_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let formula = "SUM(Costs:Gone!$A$2)*2";
    let mut book = opened(&path, formula);
    let in_file = part(&path, STAY_PART);
    book.move_sheet(GONE, COSTS.0).unwrap();
    let moved = with_formulas(&in_file, formula, "SUM(Costs!$A$2)*2");
    assert_eq!(copied(&book, dir.path()), moved);
    book.undo().unwrap();
    assert_eq!(copied(&book, dir.path()), in_file);
    book.redo().unwrap();
    save(&book, &path, SaveTarget::Document);
    assert_eq!(part(&path, STAY_PART), moved);
}
