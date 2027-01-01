// Spec: a formula in the header of a table unlinks it from the saved file, so everything that names
// it is written with the cells it covered, also on the sheets nobody edited.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source, Worksheet};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

mod support;

const TABLE_SHEET: &str = "xl/worksheets/sheet1.xml";
const READER_SHEET: &str = "xl/worksheets/sheet2.xml";
const READER_TABLE: &str = "xl/tables/table2.xml";
const LAST_READER_SHEET: &str = "xl/worksheets/sheet3.xml";
const PLAIN_SHEET: &str = "xl/worksheets/sheet4.xml";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn add_table(sheet: &mut Worksheet, name: &str, column: u16, headers: [&str; 2], numbers: &[f64]) {
    let mut row = 0;
    for number in numbers {
        row += 1;
        sheet.write_string(row, column, "x").unwrap();
        sheet.write_number(row, column + 1, *number).unwrap();
    }
    let columns = headers.map(|header| TableColumn::new().set_header(header));
    let table = Table::new().set_name(name).set_columns(&columns);
    sheet.add_table(0, column, row, column + 1, &table).unwrap();
}

// Sheet1 has Table1, Sheet2 reads it and has Table2, Sheet3 reads Table2 and Sheet4 reads
// nothing. `add` puts more on Sheet2, and `edits` changes the text of the parts.
fn source(dir: &Path, add: fn(&mut Worksheet), edits: &[(&str, &str, &str)]) -> PathBuf {
    let path = dir.join("source.xlsx");
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    add_table(sheet, "Table1", 0, ["Item", "Qty"], &[10.0, 12.0, 14.0]);
    let sheet = book.add_worksheet();
    let total = Formula::new("=SUM(Table1[Qty])").set_result("36");
    sheet.write_formula(0, 0, total).unwrap();
    add_table(sheet, "Table2", 2, ["Name", "Cost"], &[1.0, 2.0]);
    add(sheet);
    let total = Formula::new("=SUM(Table2[Cost])").set_result("3");
    let sheet = book.add_worksheet();
    sheet.write_formula(0, 0, total).unwrap();
    book.add_worksheet().write_number(0, 0, 7.0).unwrap();
    let bytes = book.save_to_buffer().unwrap();

    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        for (_, from, to) in edits.iter().filter(|(part, ..)| *part == name) {
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.contains(from), "{name}: {text}");
            bytes = text.replace(from, to).into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap();
    path
}

fn part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

fn open(path: &Path) -> Workbook {
    open_xlsx_with(path, XlsxReader::Fast).unwrap().workbook
}

struct Saved {
    path: PathBuf,
    dropped: Vec<Unsupported>,
}

impl Saved {
    fn part(&self, name: &str) -> String {
        part(&self.path, name).unwrap()
    }
}

// Saves after typing `text` in a cell of Sheet1; `saved_after_losing_a_header` loses A1, one of
// Table1.
fn saved_after_typing(source: &Path, cell: &str, text: &str) -> Saved {
    saved_after(source, |book| {
        book.set_input(SheetId(0), at(cell), text).unwrap();
    })
}

fn saved_after_losing_a_header(source: &Path) -> Saved {
    saved_after(source, |book| {
        support::lose_header(book, SheetId(0), at("A1"))
    })
}

fn saved_after(source: &Path, edit: impl FnOnce(&mut Workbook)) -> Saved {
    let mut book = open(source);
    edit(&mut book);
    let path = source.with_file_name("saved.xlsx");
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    Saved { path, dropped }
}

fn formulas_and_values(path: &Path, cells: &[(u32, &str)]) -> Vec<(String, String)> {
    let book = open(path);
    let read = |(sheet, cell): &(u32, &str)| {
        let (sheet, cell) = (SheetId(*sheet), at(cell));
        (book.input(sheet, cell), book.cell(sheet, cell).text)
    };
    cells.iter().map(read).collect()
}

// Sheet2 cannot be written whole with its table, whose part names a column its header does not
// show. Writing its reference to Table1 as cells so unlinks Table2 too, and only then does the
// copy of Sheet3 name a table the file lacks.
#[test]
fn a_table_unlinked_by_the_unlinking_of_another_leaves_no_name_behind() {
    let dir = tempfile::tempdir().unwrap();
    let stale = (READER_TABLE, r#"name="Name""#, r#"name="Stale""#);
    let source = source(dir.path(), |_| {}, &[stale]);
    let saved = saved_after_losing_a_header(&source);
    for sheet in [TABLE_SHEET, READER_SHEET] {
        assert!(!saved.part(sheet).contains("tableParts"), "{sheet}");
    }
    assert_eq!(
        formulas_and_values(&saved.path, &[(1, "A1"), (2, "A1")]),
        [
            ("=SUM(Sheet1!$B$2:$B$4)".to_string(), "36".to_string()),
            ("=SUM(Sheet2!$D$2:$D$3)".to_string(), "3".to_string()),
        ]
    );
    assert!(!saved.part(LAST_READER_SHEET).contains("Table2"));
    assert_eq!(saved.part(PLAIN_SHEET), part(&source, PLAIN_SHEET).unwrap());
}

#[test]
fn a_sheet_nobody_edited_with_a_dynamic_array_over_the_table_is_saved_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let source = source(
        dir.path(),
        |sheet| {
            let spilled = Formula::new("=Table1[Qty]*2").set_result("20");
            sheet
                .write_dynamic_array_formula(4, 0, 6, 0, spilled)
                .unwrap();
            sheet.write_number(5, 0, 24.0).unwrap();
            sheet.write_number(6, 0, 28.0).unwrap();
        },
        &[],
    );
    let body = saved_after_typing(&source, "A2", "y");
    for copied in [READER_SHEET, PLAIN_SHEET] {
        assert_eq!(body.part(copied), part(&source, copied).unwrap());
    }
    let saved = saved_after_losing_a_header(&source);
    // Only a full save writes a sheet that did not change and names nothing.
    assert_ne!(saved.part(PLAIN_SHEET), part(&source, PLAIN_SHEET).unwrap());
    let sheet = saved.part(READER_SHEET);
    assert!(sheet.contains(r#" cm="1""#), "{sheet}");
    assert!(!sheet.contains("Table1"), "{sheet}");
    let book = open(&saved.path);
    let shown = ["A5", "A6", "A7"].map(|cell| book.cell(SheetId(1), at(cell)).text);
    assert_eq!(shown, ["20", "24", "28"]);
    assert_eq!(book.input(SheetId(1), at("A5")), "=Sheet1!$B$2:$B$4*2");
}

#[test]
fn a_sheet_rewritten_for_its_references_tells_what_it_loses() {
    let dir = tempfile::tempdir().unwrap();
    let watched = (
        READER_SHEET,
        "</sheetData>",
        r#"</sheetData><cellWatches><cellWatch r="A1"/></cellWatches>"#,
    );
    let source = source(dir.path(), |_| {}, &[watched]);

    let body = saved_after_typing(&source, "A2", "y");
    assert_eq!(body.dropped, []);
    assert_eq!(
        body.part(READER_SHEET),
        part(&source, READER_SHEET).unwrap()
    );

    let header = saved_after_losing_a_header(&source);
    assert_eq!(
        header.dropped,
        [Unsupported::Tables, Unsupported::CellWatches]
    );
    assert!(!header.part(READER_SHEET).contains("cellWatch"));
}

#[test]
fn a_column_formula_of_another_table_names_the_cells_of_the_unlinked_one() {
    let dir = tempfile::tempdir().unwrap();
    let calculated = (
        READER_TABLE,
        r#"name="Cost"/>"#,
        concat!(
            r#"name="Cost"><calculatedColumnFormula>SUM(Table1[Qty])</calculatedColumnFormula>"#,
            "</tableColumn>"
        ),
    );
    let source = source(dir.path(), |_| {}, &[calculated]);
    let saved = saved_after_losing_a_header(&source);
    let table = saved.part(READER_TABLE);
    assert!(
        table.contains("<calculatedColumnFormula>SUM(Sheet1!$B$2:$B$4)</calculatedColumnFormula>"),
        "{table}"
    );
    assert!(saved.part(READER_SHEET).contains("tableParts"));
}
