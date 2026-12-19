// Spec: a selection of every row or column sets the sheet's default size, as Excel does,
// instead of one entry for each of a million rows. The size undoes with the edits around
// it, is written to sheetFormatPr and is read back from it.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::Workbook as Source;
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);

fn sheet_xml(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn saved(book: &Workbook, path: &Path) -> String {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    sheet_xml(path)
}

fn format_element(xml: &str) -> &str {
    let start = xml.find("<sheetFormatPr").unwrap();
    let end = xml[start..].find("/>").unwrap() + start;
    &xml[start..end]
}

fn source(dir: &Path) -> PathBuf {
    let path = dir.join("source.xlsx");
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    sheet.write_number(0, 0, 1.0).unwrap();
    sheet.write_number(1, 1, 2.0).unwrap();
    sheet.set_default_row_height(18);
    book.save(&path).unwrap();
    path
}

#[test]
fn a_new_sheet_has_no_default_sizes() {
    let book = Workbook::new_empty().unwrap();
    let sizes = book.sizes(SHEET);
    assert_eq!(sizes.default_row_height, None);
    assert_eq!(sizes.default_column_width, None);
}

#[test]
fn a_default_size_is_one_setting_not_one_entry_per_line() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_default_row_height(SHEET, 30.0).unwrap();
    book.set_default_column_width(SHEET, 145.0).unwrap();
    let sizes = book.sizes(SHEET);
    assert_eq!(sizes.default_row_height, Some(30.0));
    assert_eq!(sizes.default_column_width, Some(145.0));
    assert!(sizes.rows.is_empty());
    assert!(sizes.columns.is_empty());
}

#[test]
fn a_default_size_undoes_and_redoes() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_default_row_height(SHEET, 30.0).unwrap();
    book.set_default_column_width(SHEET, 145.0).unwrap();
    book.undo().unwrap();
    assert_eq!(book.sizes(SHEET).default_column_width, None);
    assert_eq!(book.sizes(SHEET).default_row_height, Some(30.0));
    book.undo().unwrap();
    assert_eq!(book.sizes(SHEET).default_row_height, None);
    book.redo().unwrap();
    book.redo().unwrap();
    let sizes = book.sizes(SHEET);
    assert_eq!(sizes.default_row_height, Some(30.0));
    assert_eq!(sizes.default_column_width, Some(145.0));
}

#[test]
fn a_default_size_and_the_entries_it_replaces_are_one_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    let row = RowIdx::clamped(2);
    book.set_row_height(SHEET, row, 60.0).unwrap();
    let before = book.sizes(SHEET);
    book.as_one_undo_step(|book| {
        book.set_default_row_height(SHEET, 30.0)?;
        book.set_row_height(SHEET, row, 30.0)
    })
    .unwrap();
    assert_eq!(book.sizes(SHEET).rows, [(row, 30.0)]);
    assert_eq!(book.sizes(SHEET).default_row_height, Some(30.0));
    book.undo().unwrap();
    assert_eq!(book.sizes(SHEET), before);
}

#[test]
fn a_default_of_zero_or_less_is_refused() {
    let mut book = Workbook::new_empty().unwrap();
    for pixels in [0.0, -4.0, f32::NAN, f32::INFINITY] {
        assert!(book.set_default_row_height(SHEET, pixels).is_err());
        assert!(book.set_default_column_width(SHEET, pixels).is_err());
    }
    assert_eq!(book.sizes(SHEET).default_row_height, None);
    assert_eq!(book.sizes(SHEET).default_column_width, None);
}

#[test]
fn the_defaults_are_written_to_the_sheet_format_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = Workbook::new_empty().unwrap();
    book.set_default_row_height(SHEET, 30.0).unwrap();
    book.set_default_column_width(SHEET, 145.0).unwrap();
    let path = dir.path().join("sized.xlsx");
    let xml = saved(&book, &path);
    let format = format_element(&xml);
    assert!(format.contains(r#" defaultRowHeight="22.5""#), "{format}");
    assert!(format.contains(r#" customHeight="1""#), "{format}");
    assert!(
        format.contains(r#" defaultColWidth="20.7109375""#),
        "{format}"
    );
    assert!(!xml.contains("<row "), "{xml}");
    assert!(!xml.contains("<col "), "{xml}");
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(reopened.sizes(SHEET), book.sizes(SHEET));
}

#[test]
fn a_default_changed_in_an_opened_file_replaces_the_one_it_had() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = open_xlsx(&source(dir.path())).unwrap().workbook;
    assert_eq!(book.sizes(SHEET).default_row_height, Some(24.0));
    book.set_default_row_height(SHEET, 40.0).unwrap();
    let path = dir.path().join("changed.xlsx");
    let xml = saved(&book, &path);
    let format = format_element(&xml);
    assert_eq!(format.matches("defaultRowHeight=").count(), 1, "{format}");
    assert!(format.contains(r#" defaultRowHeight="30""#), "{format}");
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(reopened.sizes(SHEET).default_row_height, Some(40.0));
    assert_eq!(
        reopened.input(SHEET, CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1))),
        "2"
    );
}

#[test]
fn undoing_a_default_in_an_opened_file_saves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let origin = source(dir.path());
    let mut book = open_xlsx(&origin).unwrap().workbook;
    let untouched = saved(&book, &dir.path().join("untouched.xlsx"));
    book.set_default_row_height(SHEET, 40.0).unwrap();
    book.set_default_column_width(SHEET, 90.0).unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    let undone = saved(&book, &dir.path().join("undone.xlsx"));
    assert_eq!(format_element(&undone), format_element(&untouched));
    assert_eq!(book.sizes(SHEET).default_row_height, Some(24.0));
}

#[test]
fn a_file_default_without_custom_height_is_the_applications() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    let mut book = Source::new();
    book.add_worksheet().write_number(0, 0, 1.0).unwrap();
    book.save(&path).unwrap();
    let opened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(opened.sizes(SHEET).default_row_height, None);
    assert_eq!(opened.sizes(SHEET).default_column_width, None);
}

#[test]
fn rows_with_a_stored_automatic_height_take_the_new_default_and_give_it_back() {
    let mut book = Workbook::new_empty().unwrap();
    let row = Range::new(
        CellPos::new(RowIdx::clamped(2), ColIdx::clamped(0)),
        CellPos::new(RowIdx::clamped(2), ColIdx::LAST),
    );
    book.apply_style(SHEET, row, StyleChange::Bold(true))
        .unwrap();
    assert!(book.sizes(SHEET).rows.is_empty());
    book.as_one_undo_step(|book| book.set_default_row_height(SHEET, 27.0))
        .unwrap();
    assert_eq!(book.sizes(SHEET).rows, [(RowIdx::clamped(2), 27.0)]);
    book.undo().unwrap();
    assert!(book.sizes(SHEET).rows.is_empty());
    assert_eq!(book.sizes(SHEET).default_row_height, None);
}

#[test]
fn the_widest_default_column_is_saved_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = Workbook::new_empty().unwrap();
    book.set_default_column_width(SHEET, 1790.0).unwrap();
    let path = dir.path().join("widest.xlsx");
    let xml = saved(&book, &path);
    assert!(xml.contains(r#" defaultColWidth="255.7109375""#), "{xml}");
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(reopened.sizes(SHEET).default_column_width, Some(1790.0));
}

fn edit_sheet_xml(path: &Path, edit: impl Fn(String) -> String) {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).unwrap();
            let name = file.name().to_string();
            let mut part = Vec::new();
            file.read_to_end(&mut part).unwrap();
            if name == "xl/worksheets/sheet1.xml" {
                part = edit(String::from_utf8(part).unwrap()).into_bytes();
            }
            writer
                .start_file(name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(&part).unwrap();
        }
        writer.finish().unwrap();
    }
    std::fs::write(path, out.into_inner()).unwrap();
}

#[test]
fn the_automatic_rows_ironcalc_stores_do_not_show_on_a_sheet_with_short_rows() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_default_row_height(SHEET, 15.0).unwrap();
    let row = Range::parse_a1("A3:A3").unwrap();
    book.set_rows_hidden(SHEET, row, true).unwrap();
    book.set_rows_hidden(SHEET, row, false).unwrap();
    assert!(book.sizes(SHEET).rows.is_empty());
    let size = book.row_sizes(SHEET, &[RowIdx::clamped(2)])[0];
    assert_eq!((size.pixels, size.own), (15.0, false));
}

#[test]
fn a_row_the_file_gives_no_height_does_not_show_on_a_sheet_with_short_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.set_default_row_height(11.25);
    let bold = rust_xlsxwriter::Format::new().set_bold();
    sheet.set_row_format(2, &bold).unwrap();
    sheet.write_number(0, 0, 1.0).unwrap();
    source.save(&path).unwrap();
    edit_sheet_xml(&path, |xml| {
        xml.replace(r#" ht="11.25" customHeight="1""#, "")
    });
    let book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(book.sizes(SHEET).default_row_height, Some(15.0));
    assert!(book.sizes(SHEET).rows.is_empty());
}

#[test]
fn a_row_the_file_gives_a_height_without_the_custom_flag_draws_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("automatic.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.set_row_height(1, 30).unwrap();
    sheet.write_number(1, 0, 1.0).unwrap();
    source.save(&path).unwrap();
    edit_sheet_xml(&path, |xml| xml.replace(r#" customHeight="1""#, ""));
    let book = open_xlsx(&path).unwrap().workbook;
    let size = book.row_sizes(SHEET, &[RowIdx::clamped(1)])[0];
    assert_eq!((size.pixels, size.own), (40.0, false));
    assert_eq!(book.sizes(SHEET).rows, [(RowIdx::clamped(1), 40.0)]);
}
