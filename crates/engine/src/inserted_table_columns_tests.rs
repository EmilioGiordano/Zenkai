// Columns inserted inside, before and after a table.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Table, TableColumn, Workbook as Source};
use zenkai_types::{CellPos, ColIdx, Language, RowIdx, SheetId};

use crate::XlsxReader;
use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

// The first name Excel would give a new column is taken.
const HEADERS: [&str; 4] = ["Item", "Quantity", "Column1", "Price"];
const QUANTITY: usize = 1;
const PRICE: usize = 3;
const FORMULA_COLUMN: usize = 7;
const TABLE_SHEET: SheetId = SheetId(0);
const OTHER_SHEET: SheetId = SheetId(1);

const FORMULAS: [&str; 5] = [
    "=SUM(Sales[[Quantity]:[Price]])",
    "=SUM(Sales[[#This Row],[Quantity]:[Price]])",
    "=SUM(Sales[Price])",
    "=COLUMNS(Sales)",
    "=SUM(Sales)",
];

pub(crate) fn cell(row: usize, column: usize) -> CellPos {
    CellPos::new(
        RowIdx::new(u32::try_from(row).unwrap()).unwrap(),
        ColIdx::new(u16::try_from(column).unwrap()).unwrap(),
    )
}

// The table Sales over A1:D4 with 1, 2, 3 under Quantity, ten times that under Column1 and a
// hundred times under Price.
fn sales_book(path: &Path) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 1u32..=3 {
        sheet.write_string(row, 0, "x").unwrap();
        for (column, times) in [(1, 1), (2, 10), (3, 100)] {
            sheet.write_number(row, column, row * times).unwrap();
        }
    }
    let columns = HEADERS.map(|header| TableColumn::new().set_header(header));
    let table = Table::new().set_name("Sales").set_columns(&columns);
    sheet.add_table(0, 0, 3, 3, &table).unwrap();
    source.add_worksheet();
    source.save(path).unwrap();

    let mut book = open_xlsx(path).unwrap().workbook;
    for (row, formula) in FORMULAS.iter().enumerate() {
        for sheet in [TABLE_SHEET, OTHER_SHEET] {
            book.set_input(sheet, cell(row, FORMULA_COLUMN), formula)
                .unwrap();
        }
    }
    book
}

// Every cell of both sheets, as (what was entered, what it shows).
fn contents(book: &Workbook) -> Vec<(String, String)> {
    [TABLE_SHEET, OTHER_SHEET]
        .into_iter()
        .flat_map(|sheet| (0..6).flat_map(move |row| (0..12).map(move |at| (sheet, cell(row, at)))))
        .map(|(sheet, at)| (book.input(sheet, at), book.cell(sheet, at).text))
        .collect()
}

pub(crate) fn assert_as_a_full_evaluation(book: &Workbook, step: &str) {
    let model = book.model.get_model();
    let mut full = ironcalc::base::Model::from_bytes(&model.to_bytes(), "en").unwrap();
    full.set_parser_tables(model.parser_tables().clone());
    full.evaluate();
    let sheets = model.workbook.worksheets.iter();
    for (kept, full) in sheets.zip(&full.workbook.worksheets) {
        assert!(kept.sheet_data == full.sheet_data, "{step}: {}", kept.name);
    }
}

fn headers(book: &Workbook, first: usize, count: usize) -> Vec<String> {
    (first..first + count)
        .map(|column| book.input(TABLE_SHEET, cell(0, column)))
        .collect()
}

fn edit_table_part(path: &Path, from: &str, to: &str) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name == "xl/tables/table1.xml" {
            let xml = String::from_utf8(body).unwrap();
            assert!(xml.contains(from), "{from} in {xml}");
            body = xml.replacen(from, to, 1).into_bytes();
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&body).unwrap();
    }
    writer.finish().unwrap();
}

fn insert(book: &mut Workbook, at: usize, count: u16) {
    book.insert_columns(TABLE_SHEET, cell(0, at).col, count)
        .unwrap();
}

#[test]
fn columns_inserted_around_and_inside_a_table_read_what_excel_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let saved = dir.path().join("saved.xlsx");
    for (at, count) in (0..=HEADERS.len()).flat_map(|at| [(at, 1u16), (at, 2)]) {
        let step = format!("{count} columns at {at}");
        let added = usize::from(count);
        let mut book = sales_book(&path);
        let typed = contents(&book);
        let texts: Vec<String> = (0..FORMULAS.len())
            .map(|row| book.input(OTHER_SHEET, cell(row, FORMULA_COLUMN)))
            .collect();
        let depth = book.undo_depth();

        insert(&mut book, at, count);
        assert_eq!(book.undo_depth(), depth + 1, "{step}");
        let inside = (1..HEADERS.len()).contains(&at);
        let first = if at == 0 { added } else { 0 };
        let mut names = HEADERS.map(String::from).to_vec();
        if inside {
            let new = ["Column2", "Column3"].map(String::from);
            names.splice(at..at, new.into_iter().take(added));
        }
        assert_eq!(headers(&book, first, names.len()), names, "{step}");
        assert_eq!(headers(&book, first + names.len(), 1), [""], "{step}");

        // In the first new column, on the row the [#This Row] formula reads.
        book.set_input(TABLE_SHEET, cell(1, at), "1000").unwrap();
        let in_table = if inside { 1000 } else { 0 };
        let in_span = if (QUANTITY + 1..=PRICE).contains(&at) {
            1000
        } else {
            0
        };
        let values = [
            666 + in_span,
            111 + in_span,
            600,
            names.len(),
            666 + in_table,
        ];
        let assert_grown = |book: &Workbook, state: &str| {
            for (sheet, column) in [
                (TABLE_SHEET, FORMULA_COLUMN + added),
                (OTHER_SHEET, FORMULA_COLUMN),
            ] {
                for (row, (text, value)) in texts.iter().zip(values).enumerate() {
                    let from = cell(row, column);
                    assert_eq!(&book.input(sheet, from), text, "{step}, {state}");
                    let shown = book.cell(sheet, from).text;
                    assert_eq!(shown, value.to_string(), "{step}, {state}: {text}");
                }
            }
            assert_eq!(headers(book, first, names.len()), names, "{step}, {state}");
        };
        assert_grown(&book, "inserted");
        assert_as_a_full_evaluation(&book, &step);
        let grown = contents(&book);

        let snapshot = book.save_snapshot(&saved, SaveTarget::Copy).unwrap();
        assert_eq!(snapshot.dropped(), &[], "{step}");
        save_xlsx(snapshot).unwrap();
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            assert_grown(
                &open_xlsx_with(&saved, reader).unwrap().workbook,
                "reopened",
            );
        }

        book.undo().unwrap();
        book.undo().unwrap();
        assert_eq!(contents(&book), typed, "{step}, undone");
        assert_as_a_full_evaluation(&book, &step);
        book.redo().unwrap();
        book.redo().unwrap();
        assert_eq!(contents(&book), grown, "{step}, redone");
        assert_as_a_full_evaluation(&book, &step);
    }
}

// An insert no longer hides from a later delete that the formula names the column.
#[test]
fn a_column_deleted_after_an_insert_inside_the_table_gives_ref() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = sales_book(&dir.path().join("sales.xlsx"));
    insert(&mut book, 2, 1);
    let reader = cell(0, FORMULA_COLUMN);
    book.delete_columns(TABLE_SHEET, cell(0, 2).col, 1).unwrap();
    assert_eq!(book.input(OTHER_SHEET, reader), FORMULAS[0]);
    assert_eq!(book.cell(OTHER_SHEET, reader).text, "666");
    book.delete_columns(TABLE_SHEET, cell(0, PRICE).col, 1)
        .unwrap();
    assert_eq!(book.cell(OTHER_SHEET, reader).text, "#REF!");
}

#[test]
fn new_columns_are_named_in_the_interface_language() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = sales_book(&dir.path().join("sales.xlsx"));
    book.set_display_language(Language::Spanish);
    insert(&mut book, 1, 1);
    insert(&mut book, 1, 1);
    let expected = ["Item", "Columna2", "Columna1", "Quantity"];
    assert_eq!(headers(&book, 0, 4), expected);
    book.set_input(TABLE_SHEET, cell(1, 1), "5").unwrap();
    book.set_input(OTHER_SHEET, cell(0, 0), "=SUM(Sales[Columna2])")
        .unwrap();
    assert_eq!(book.cell(OTHER_SHEET, cell(0, 0)).text, "5");
}

fn assert_dropped_with_no_header(book: &mut Workbook, saved: &Path, case: &str) {
    let before = contents(book);
    let depth = book.undo_depth();
    insert(book, 2, 2);
    assert_eq!(book.undo_depth(), depth + 1, "{case}");
    assert_eq!(headers(book, 2, 2), ["", ""], "{case}");
    assert_eq!(headers(book, 4, 2), HEADERS[2..], "{case}");
    let snapshot = book.save_snapshot(saved, SaveTarget::Copy).unwrap();
    let dropped = snapshot.dropped();
    assert!(
        dropped.contains(&Unsupported::Tables),
        "{case}: {dropped:?}"
    );
    book.undo().unwrap();
    assert_eq!(contents(book), before, "{case}, undone");
}

// The cells are a plain range once the insert drops their table.
#[test]
fn a_table_the_insert_drops_takes_no_header() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    let saved = dir.path().join("saved.xlsx");
    for (case, from, to) in [
        ("query", "<table ", r#"<table tableType="queryTable" "#),
        ("XML map", "<table ", r#"<table tableType="xml" "#),
        ("no id left", r#"id="4""#, r#"id="4294967295""#),
    ] {
        sales_book(&path);
        edit_table_part(&path, from, to);
        let mut book = open_xlsx(&path).unwrap().workbook;
        assert_dropped_with_no_header(&mut book, &saved, case);
    }

    let mut book = sales_book(&path);
    book.set_input(TABLE_SHEET, cell(0, 0), "=\"Renamed\"")
        .unwrap();
    assert_dropped_with_no_header(&mut book, &saved, "a formula in the header");
}
