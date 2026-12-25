// Spec: sizes a file makes up, overlapping column entries, entries pushed past the sheet
// and defaults that round to nothing never reach what is drawn or what a sheet default
// overwrites.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{ColIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

// A workbook whose sheet has `cols` before its data, `rows` after it, and `format` as its
// format settings.
fn with_sheet_parts(path: &Path, format: Option<&str>, cols: &str, rows: &str) {
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet().write_number(0, 0, 1.0).unwrap();
    let bytes = source.save_to_buffer().unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = String::new();
        entry.read_to_string(&mut body).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            if let Some(format) = format {
                body = body.replacen(r#"<sheetFormatPr defaultRowHeight="15"/>"#, format, 1);
            }
            if !rows.is_empty() {
                body = body.replacen("</sheetData>", &format!("{rows}</sheetData>"), 1);
            }
            if !cols.is_empty() {
                body = body.replacen("<sheetData", &format!("<cols>{cols}</cols><sheetData"), 1);
            }
        }
        out.start_file(name, options).unwrap();
        out.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn width_at(book: &Workbook, index: i64) -> Option<f32> {
    let col = ColIdx::clamped(index);
    book.sizes(SHEET)
        .columns
        .iter()
        .find(|span| span.first <= col && col <= span.last)
        .map(|span| span.width)
}

fn saved_sheet(book: &Workbook, path: &Path) -> String {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn a_sheet_default_never_overwrites_a_column_whose_own_entry_comes_first() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlap.xlsx");
        with_sheet_parts(
            &path,
            None,
            r#"<col min="3" max="4" width="30" customWidth="1"/><col min="1" max="10" width="10"/>"#,
            "",
        );
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(width_at(&book, 2), Some(210.0), "{reader:?}");
        book.set_default_column_width(SHEET, 145.0).unwrap();
        assert_eq!(width_at(&book, 2), Some(210.0), "{reader:?}");
        assert_eq!(width_at(&book, 3), Some(210.0), "{reader:?}");
        for size in book.column_sizes(SHEET, &[0, 9].map(|col| ColIdx::new(col).unwrap())) {
            assert_eq!((size.pixels, size.own), (145.0, false), "{reader:?}");
        }
        book.undo().unwrap();
        assert_eq!(width_at(&book, 2), Some(210.0), "{reader:?}");
    }
}

#[test]
fn a_sheet_default_ignores_an_entry_an_insert_pushed_past_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pushed.xlsx");
    with_sheet_parts(
        &path,
        None,
        r#"<col min="16383" max="16383" width="30" customWidth="1"/><col min="16384" max="16384" width="10"/>"#,
        "",
    );
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.insert_columns(SHEET, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    assert_eq!(width_at(&book, 16_383), Some(210.0));
    book.set_default_column_width(SHEET, 145.0).unwrap();
    assert_eq!(width_at(&book, 16_383), Some(210.0));
}

#[test]
fn a_column_entry_that_ends_past_the_sheet_is_cut_at_its_last_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("past.xlsx");
    with_sheet_parts(
        &path,
        None,
        r#"<col min="2" max="16383" width="20" customWidth="1"/><col min="16384" max="16384" width="30" customWidth="1"/>"#,
        "",
    );
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.insert_columns(SHEET, ColIdx::new(0).unwrap(), 2)
        .unwrap();
    let sizes = book.sizes(SHEET);
    assert!(sizes.columns.iter().all(|span| span.last <= ColIdx::LAST));
    assert!(sizes.columns.iter().any(|span| span.last == ColIdx::LAST));
}

#[test]
fn defaults_that_round_to_no_pixel_are_no_defaults() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiny.xlsx");
        with_sheet_parts(
            &path,
            Some(
                r#"<sheetFormatPr defaultColWidth="0.001" defaultRowHeight="0.2" customHeight="1"/>"#,
            ),
            "",
            "",
        );
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        let sizes = book.sizes(SHEET);
        assert_eq!(sizes.default_column_width, None, "{reader:?}");
        assert_eq!(sizes.default_row_height, None, "{reader:?}");
        assert_eq!(
            book.column_sizes(SHEET, &[ColIdx::clamped(4)])[0].pixels,
            64.0
        );
        assert_eq!(
            book.row_sizes(SHEET, &[zenkai_types::RowIdx::clamped(4)])[0].pixels,
            20.0
        );
    }
}

#[test]
fn a_default_that_would_round_to_no_pixel_is_refused_and_never_saved_as_zero() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = Workbook::new_empty().unwrap();
    assert!(book.set_default_column_width(SHEET, 0.4).is_err());
    assert!(book.set_default_row_height(SHEET, 0.4).is_err());
    book.set_default_column_width(SHEET, 1.0).unwrap();
    let xml = saved_sheet(&book, &dir.path().join("one.xlsx"));
    assert!(!xml.contains(r#"defaultColWidth="0""#), "{xml}");
    assert_eq!(book.sizes(SHEET).default_column_width, Some(1.0));
}

#[test]
fn hostile_overlapping_entries_are_resolved_without_visiting_every_column_of_each() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("many.xlsx");
    let cols: String = (1..=4000)
        .map(|_| r#"<col min="1" max="16383" width="20" customWidth="1"/>"#)
        .collect();
    with_sheet_parts(&path, None, &cols, "");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(book.sizes(SHEET).columns.len(), 1);
    book.set_column_widths(SHEET, &[(ColIdx::clamped(0), ColIdx::LAST, 145.0)])
        .unwrap();
    assert_eq!(width_at(&book, 16_383), Some(145.0));
    assert_eq!(width_at(&book, 0), Some(145.0));
}

#[test]
fn a_sheet_default_height_does_not_overwrite_a_row_whose_first_entry_is_custom() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rows.xlsx");
        with_sheet_parts(
            &path,
            None,
            "",
            r#"<row r="3" ht="30" customHeight="1"/><row r="3" ht="15"/>"#,
        );
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        let height_of_row_3 = |book: &Workbook| {
            book.sizes(SHEET)
                .rows
                .iter()
                .find(|(row, _)| row.get() == 2)
                .map(|(_, height)| *height)
        };
        assert_eq!(height_of_row_3(&book), Some(40.0), "{reader:?}");
        book.set_default_row_height(SHEET, 27.0).unwrap();
        assert_eq!(height_of_row_3(&book), Some(40.0), "{reader:?}");
        assert_eq!(book.sizes(SHEET).default_row_height, Some(27.0));
        book.undo().unwrap();
        assert_eq!(height_of_row_3(&book), Some(40.0), "{reader:?}");
    }
}
