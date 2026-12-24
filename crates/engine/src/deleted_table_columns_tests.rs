// Columns of a table deleted through the edits the app's Delete Columns command calls.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Table, TableColumn, Workbook as Source};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

const HEADERS: [&str; 5] = ["Item", "Quantity", "Middle", "Extra", "Price"];
// The data under HEADERS, the first as text.
const DATA: [[f64; 5]; 3] = [
    [0.0, 1.0, 10.0, 1000.0, 100.0],
    [0.0, 2.0, 20.0, 2000.0, 200.0],
    [0.0, 3.0, 30.0, 3000.0, 300.0],
];
const FORMULA_COLUMN: usize = 6;
const TABLE_SHEET: SheetId = SheetId(0);
const OTHER_SHEET: SheetId = SheetId(1);

enum Reads {
    // The columns at both ends of a span the formula names.
    Named(usize, usize),
    // The same span of the formula's own row, `[#This Row]`.
    NamedInRow(usize, usize),
    // Cells no column is named for, which only lose the ones deleted.
    Cells(usize, usize),
}

// One formula for each row, from the first, where `[#This Row]` stays in the table's rows.
const FORMULAS: [(&str, Reads); 13] = [
    ("=SUM(Sales[[Quantity]:[Price]])", Reads::Named(1, 4)),
    (
        "=SUM(Sales[[#This Row],[Quantity]:[Price]])",
        Reads::NamedInRow(1, 4),
    ),
    ("=Sales[[#This Row],[Quantity]]*1", Reads::NamedInRow(1, 1)),
    (
        "=SUM(Sales[[#This Row],[Item]:[Middle]])",
        Reads::NamedInRow(0, 2),
    ),
    ("=SUM(Sales[[#All],[Quantity]:[Price]])", Reads::Named(1, 4)),
    ("=SUM(Sales[[Quantity]:[Middle]])", Reads::Named(1, 2)),
    ("=SUM(Sales[Quantity])", Reads::Named(1, 1)),
    ("=SUM(Sales[[#All],[Price]])", Reads::Named(4, 4)),
    ("=SUM(Sales[[Item]:[Extra]])", Reads::Named(0, 3)),
    ("=SUM(Sales[#Data])", Reads::Cells(0, 4)),
    ("=SUM(Sales[])", Reads::Cells(0, 4)),
    ("=SUM(Sheet1!$B$2:$E$4)", Reads::Cells(1, 4)),
    ("=SUM(Sheet1!B2:D4)", Reads::Cells(1, 3)),
];

fn sales_book(path: &Path) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, values) in (1..).zip(DATA) {
        sheet.write_string(row, 0, "x").unwrap();
        for (column, value) in (0..).zip(values).skip(1) {
            sheet.write_number(row, column, value).unwrap();
        }
    }
    let columns: Vec<TableColumn> = HEADERS
        .iter()
        .map(|header| TableColumn::new().set_header(*header))
        .collect();
    let table = Table::new().set_name("Sales").set_columns(&columns);
    sheet.add_table(0, 0, 3, 4, &table).unwrap();
    source.add_worksheet();
    source.save(path).unwrap();

    let mut book = open_xlsx(path).unwrap().workbook;
    for (row, (formula, _)) in FORMULAS.iter().enumerate() {
        for sheet in [TABLE_SHEET, OTHER_SHEET] {
            book.set_input(sheet, cell(row, FORMULA_COLUMN), formula)
                .unwrap();
        }
    }
    book
}

fn cell(row: usize, column: usize) -> CellPos {
    CellPos::new(
        RowIdx::new(u32::try_from(row).unwrap()).unwrap(),
        ColIdx::new(u16::try_from(column).unwrap()).unwrap(),
    )
}

// What Excel gives: #REF! once a named column is gone, or no cell is left to read.
fn expected(row: usize, reads: &Reads, deleted: &[usize]) -> String {
    let (first, last) = match *reads {
        Reads::Named(first, last) | Reads::NamedInRow(first, last) | Reads::Cells(first, last) => {
            (first, last)
        }
    };
    let named = !matches!(reads, Reads::Cells(..));
    let left: Vec<usize> = (first..=last)
        .filter(|column| !deleted.contains(column))
        .collect();
    let lost_end = deleted.contains(&first) || deleted.contains(&last);
    if left.is_empty() || (named && lost_end) {
        return "#REF!".to_string();
    }
    let rows = match reads {
        Reads::NamedInRow(..) => &DATA[row - 1..row],
        _ => &DATA[..],
    };
    let sum: f64 = rows
        .iter()
        .flat_map(|values| left.iter().map(|column| values[*column]))
        .sum();
    sum.to_string()
}

fn assert_reads(book: &Workbook, deleted: &[usize], step: &str) {
    let moved_to = FORMULA_COLUMN - deleted.len();
    for (row, (formula, reads)) in FORMULAS.iter().enumerate() {
        for (sheet, column) in [(TABLE_SHEET, moved_to), (OTHER_SHEET, FORMULA_COLUMN)] {
            assert_eq!(
                book.cell(sheet, cell(row, column)).text,
                expected(row, reads, deleted),
                "{step}, without {deleted:?}, sheet {}: {formula}, now {}",
                sheet.0,
                book.input(sheet, cell(row, column))
            );
        }
    }
}

fn assert_as_a_full_evaluation(book: &Workbook, step: &str) {
    let model = book.model.get_model();
    let mut full = ironcalc::base::Model::from_bytes(&model.to_bytes(), "en").unwrap();
    full.set_parser_tables(model.parser_tables().clone());
    full.evaluate();
    let sheets = model.workbook.worksheets.iter();
    for (kept, full) in sheets.zip(&full.workbook.worksheets) {
        assert!(kept.sheet_data == full.sheet_data, "{step}: {}", kept.name);
    }
}

fn inputs(book: &Workbook) -> Vec<String> {
    [TABLE_SHEET, OTHER_SHEET]
        .into_iter()
        .flat_map(|sheet| {
            (0..FORMULAS.len()).flat_map(move |row| {
                (0..=FORMULA_COLUMN).map(move |column| (sheet, cell(row, column)))
            })
        })
        .map(|(sheet, at)| book.input(sheet, at))
        .collect()
}

fn table_reference(book: &Workbook) -> Option<String> {
    let tables = book.model.get_model().parser_tables();
    tables.get("Sales").map(|table| table.reference.clone())
}

fn runs_of(deleted: &[usize]) -> Vec<(ColIdx, u16)> {
    let mut runs: Vec<(ColIdx, u16)> = Vec::new();
    for column in deleted {
        match runs.last_mut() {
            Some((first, count)) if usize::from(first.get() + *count) == *column => *count += 1,
            _ => runs.push((cell(0, *column).col, 1)),
        }
    }
    runs
}

fn delete(book: &mut Workbook, deleted: &[usize]) {
    match runs_of(deleted).as_slice() {
        [(first, count)] => book.delete_columns(TABLE_SHEET, *first, *count).unwrap(),
        runs => book.delete_column_runs(TABLE_SHEET, runs).unwrap(),
    }
}

#[test]
fn every_choice_of_deleted_table_columns_reads_what_excel_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    for choice in 1u32..1 << HEADERS.len() {
        let deleted: Vec<usize> = (0..HEADERS.len())
            .filter(|column| choice & (1 << column) != 0)
            .collect();
        let mut book = sales_book(&path);
        assert_reads(&book, &[], "typed");
        let typed = inputs(&book);

        delete(&mut book, &deleted);
        assert_reads(&book, &deleted, "deleted");
        assert_as_a_full_evaluation(&book, "deleted");
        let shown = inputs(&book);

        book.undo().unwrap();
        assert_eq!(inputs(&book), typed, "undone, without {deleted:?}");
        assert_reads(&book, &[], "undone");
        assert_as_a_full_evaluation(&book, "undone");
        assert_eq!(table_reference(&book).as_deref(), Some("A1:E4"));

        book.redo().unwrap();
        assert_eq!(inputs(&book), shown, "redone, without {deleted:?}");
        assert_reads(&book, &deleted, "redone");
        assert_as_a_full_evaluation(&book, "redone");

        let saved = dir.path().join("saved.xlsx");
        save_xlsx(book.save_snapshot(&saved, SaveTarget::Copy).unwrap()).unwrap();
        let reopened = open_xlsx(&saved).unwrap().workbook;
        assert_eq!(inputs(&reopened), shown, "reopened, without {deleted:?}");
        assert_reads(&reopened, &deleted, "reopened");

        book.undo().unwrap();
        save_xlsx(book.save_snapshot(&saved, SaveTarget::Copy).unwrap()).unwrap();
        let reopened = open_xlsx(&saved).unwrap().workbook;
        assert_eq!(inputs(&reopened), typed, "undone and reopened");
        assert_reads(&reopened, &[], "undone and reopened");
        assert_eq!(table_reference(&reopened).as_deref(), Some("A1:E4"));
    }
}

// The formulas a table column calculates name columns of their own row.
#[test]
fn a_formula_inside_the_table_loses_the_column_it_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = sales_book(&dir.path().join("sales.xlsx"));
    let extra = CellPos::parse_a1("D3").unwrap();
    let formula = "=SUM(Sales[[#This Row],[Quantity]:[Middle]])";
    book.set_input(TABLE_SHEET, extra, formula).unwrap();
    assert_eq!(book.cell(TABLE_SHEET, extra).text, "22");

    delete(&mut book, &[2]);
    let moved = CellPos::parse_a1("C3").unwrap();
    assert_eq!(book.cell(TABLE_SHEET, moved).text, "#REF!");
    assert_as_a_full_evaluation(&book, "deleted");
    book.undo().unwrap();
    assert_eq!(book.input(TABLE_SHEET, extra), formula);
    assert_eq!(book.cell(TABLE_SHEET, extra).text, "22");
}

#[test]
fn a_formula_reading_a_lost_column_is_evaluated_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = sales_book(&dir.path().join("sales.xlsx"));
    let reader = CellPos::parse_a1("C1").unwrap();
    book.set_input(OTHER_SHEET, reader, "=IFERROR(G1,\"lost\")")
        .unwrap();
    assert_eq!(book.cell(OTHER_SHEET, reader).text, "6666");
    delete(&mut book, &[4]);
    assert_eq!(book.cell(OTHER_SHEET, reader).text, "lost");
    book.undo().unwrap();
    assert_eq!(book.cell(OTHER_SHEET, reader).text, "6666");
}

// Enough rows for the engine to keep each filled column as one area.
const FILLED_ROWS: u32 = 600;

fn filled_book(path: &Path) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 1..=FILLED_ROWS {
        for column in 0..5 {
            sheet
                .write_number(row, column, f64::from(row * (u32::from(column) + 1)))
                .unwrap();
        }
    }
    let columns: Vec<TableColumn> = HEADERS
        .iter()
        .map(|header| TableColumn::new().set_header(*header))
        .collect();
    let table = Table::new().set_name("Sales").set_columns(&columns);
    sheet.add_table(0, 0, FILLED_ROWS, 4, &table).unwrap();
    source.save(path).unwrap();

    let mut book = open_xlsx(path).unwrap().workbook;
    for (column, formula) in [
        ("G", "=Sales[[#This Row],[Price]]*2"),
        ("H", "=SUM(Sales[[#This Row],[Quantity]:[Price]])"),
        ("I", "=G2+1"),
        ("J", "=C2*2"),
        ("K", "=SUM(Sales[Price])+B2"),
    ] {
        let first = CellPos::parse_a1(&format!("{column}2")).unwrap();
        let last = FILLED_ROWS + 1;
        let range = Range::parse_a1(&format!("{column}2:{column}{last}")).unwrap();
        book.set_input(TABLE_SHEET, first, formula).unwrap();
        book.fill(TABLE_SHEET, range, true).unwrap();
    }
    book
}

fn row_texts(book: &Workbook, row: u32, columns: &str) -> Vec<String> {
    columns
        .chars()
        .map(|column| {
            let at = CellPos::parse_a1(&format!("{column}{row}")).unwrap();
            book.cell(TABLE_SHEET, at).text
        })
        .collect()
}

#[test]
fn filled_formulas_lose_a_deleted_table_column_and_get_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = filled_book(&dir.path().join("filled.xlsx"));
    let total = 5 * FILLED_ROWS * (FILLED_ROWS + 1) / 2;
    let row = 301;
    let filled = ["3000", "4200", "3001", "1800", &(total + 600).to_string()];
    assert_eq!(row_texts(&book, row, "GHIJK"), filled);
    assert_as_a_full_evaluation(&book, "filled");

    for step in ["deleted", "deleted again"] {
        if step == "deleted" {
            delete(&mut book, &[4]);
        } else {
            book.redo().unwrap();
        }
        assert_eq!(
            row_texts(&book, row, "FGHIJ"),
            ["#REF!", "#REF!", "#REF!", "1800", "#REF!"],
            "{step}"
        );
        assert_as_a_full_evaluation(&book, step);
        book.undo().unwrap();
        assert_eq!(row_texts(&book, row, "GHIJK"), filled, "{step}, undone");
        assert_as_a_full_evaluation(&book, "undone");
    }

    let price = CellPos::parse_a1("E301").unwrap();
    book.set_input(TABLE_SHEET, price, "0").unwrap();
    assert_eq!(row_texts(&book, row, "GHI"), ["0", "2700", "1"]);
    assert_as_a_full_evaluation(&book, "edited after the undo");
}
