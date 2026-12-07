// Spec (#489): a row shown again after a filter or Hide keeps the height it had before it
// was hidden, and a row that had none writes no `ht` on save.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ShownValues};

const SHEET: SheetId = SheetId(0);

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn row(number: u32) -> RowIdx {
    RowIdx::clamped(i64::from(number) - 1)
}

fn names(values: &[&str]) -> Option<ShownValues> {
    Some(ShownValues {
        values: values.iter().map(|value| value.to_string()).collect(),
        blanks: false,
    })
}

fn table() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let cells: Vec<Vec<String>> = ["Name", "x", "y", "x", "z", "y"]
        .iter()
        .map(|cell| vec![cell.to_string()])
        .collect();
    book.set_inputs(SHEET, CellPos::parse_a1("A1").unwrap(), &cells)
        .unwrap();
    book
}

fn saved_xml(book: &Workbook, path: &Path) -> String {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn row_tag(xml: &str, number: u32) -> &str {
    let start = xml.find(&format!(r#"<row r="{number}""#)).unwrap();
    let end = start + xml[start..].find('>').unwrap();
    &xml[start..=end]
}

fn height_attribute(tag: &str) -> &str {
    let start = tag.find(" ht=\"").unwrap() + 1;
    let end = start + tag[start..].find('"').unwrap() + 1;
    let end = end + tag[end..].find('"').unwrap() + 1;
    &tag[start..end]
}

fn assert_no_row_has_a_height(xml: &str) {
    assert!(!xml.contains(" ht=\""), "{xml}");
    assert!(!xml.contains("customHeight"), "{xml}");
    assert!(!xml.contains("hidden"), "{xml}");
}

fn filtered_by_x(book: &mut Workbook) {
    book.toggle_auto_filter(SHEET, range("A1:A6")).unwrap();
    book.set_column_filter(SHEET, ColIdx::clamped(0), names(&["x"]))
        .unwrap();
}

#[test]
fn rows_shown_by_clearing_a_filter_write_no_height() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = table();
    filtered_by_x(&mut book);
    let hiding = saved_xml(&book, &dir.path().join("filtered.xlsx"));
    assert!(row_tag(&hiding, 3).contains(r#"hidden="1""#), "{hiding}");
    book.clear_filters(SHEET).unwrap();
    assert_no_row_has_a_height(&saved_xml(&book, &dir.path().join("cleared.xlsx")));
}

#[test]
fn rows_shown_by_clearing_a_filter_write_no_height_in_a_file_saved_before() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    saved_xml(&table(), &path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    filtered_by_x(&mut book);
    saved_xml(&book, &path);
    book.clear_filters(SHEET).unwrap();
    assert_no_row_has_a_height(&saved_xml(&book, &path));
}

#[test]
fn rows_shown_by_the_filter_after_undo_and_redo_write_no_height() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = table();
    filtered_by_x(&mut book);
    book.clear_filters(SHEET).unwrap();
    book.undo().unwrap();
    let hidden = saved_xml(&book, &dir.path().join("undone.xlsx"));
    assert!(row_tag(&hidden, 3).contains(r#"hidden="1""#), "{hidden}");
    book.redo().unwrap();
    assert_no_row_has_a_height(&saved_xml(&book, &dir.path().join("redone.xlsx")));
}

#[test]
fn a_row_with_its_own_height_keeps_it_through_a_filter() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = table();
    book.set_row_height(SHEET, row(2), 40.0).unwrap();
    book.set_row_height(SHEET, row(3), 40.0).unwrap();
    filtered_by_x(&mut book);
    book.clear_filters(SHEET).unwrap();
    let xml = saved_xml(&book, &dir.path().join("tall.xlsx"));
    let tall = row_tag(&xml, 3);
    assert!(tall.contains(r#"customHeight="1""#), "{xml}");
    assert!(!tall.contains("hidden"), "{xml}");
    assert_eq!(
        height_attribute(tall),
        height_attribute(row_tag(&xml, 2)),
        "{xml}"
    );
    assert!(!row_tag(&xml, 5).contains(" ht=\""), "{xml}");
}

#[test]
fn rows_shown_with_unhide_write_no_height() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = table();
    book.set_rows_hidden(SHEET, range("A3:A5"), true).unwrap();
    let hiding = saved_xml(&book, &dir.path().join("hidden.xlsx"));
    assert!(row_tag(&hiding, 4).contains(r#"hidden="1""#), "{hiding}");
    book.set_rows_hidden(SHEET, range("A3:A5"), false).unwrap();
    assert_no_row_has_a_height(&saved_xml(&book, &dir.path().join("shown.xlsx")));
}

#[test]
fn a_row_with_its_own_height_keeps_it_through_hide_and_unhide() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = table();
    book.set_row_height(SHEET, row(4), 40.0).unwrap();
    book.set_rows_hidden(SHEET, range("A3:A5"), true).unwrap();
    book.set_rows_hidden(SHEET, range("A3:A5"), false).unwrap();
    let xml = saved_xml(&book, &dir.path().join("tall.xlsx"));
    assert!(row_tag(&xml, 4).contains(r#"customHeight="1""#), "{xml}");
    assert!(!xml.contains("hidden"), "{xml}");
    assert!(!row_tag(&xml, 3).contains(" ht=\""), "{xml}");
    assert!(!row_tag(&xml, 5).contains(" ht=\""), "{xml}");
}
