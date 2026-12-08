// Spec (#489): a row shown again after a filter or Hide keeps the height it had before it
// was hidden, and a row that had none writes no `ht` on save.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;

use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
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

const BLOCK_ROWS: u32 = 16;

// As Excel writes it, with `spans` on every row, which this application never writes: a row
// that still has it was copied from the file. Row 3 is auto-fitted to 16, row 5 hidden with
// no height, row 7 set by hand, row 38 hidden with a height of 16.
fn excel_file(path: &Path) {
    let rows: String = (1..=40u32)
        .map(|number| {
            let attributes = match number {
                3 => r#" ht="16""#,
                5 => r#" hidden="1""#,
                7 => r#" ht="30" customHeight="1""#,
                38 => r#" ht="16" hidden="1""#,
                _ => "",
            };
            format!(
                r#"<row r="{number}" spans="1:1"{attributes}><c r="A{number}"><v>{number}</v></c></row>"#
            )
        })
        .collect();
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:A40"/><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/><sheetData>{rows}</sheetData><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#
    );
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#.to_string(),
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_string(),
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_string(),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_string(),
        ),
        (
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#.to_string(),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::FileOptions::default();
    for (name, body) in parts {
        zip.start_file(name, options).unwrap();
        std::io::Write::write_all(&mut zip, body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn file_xml(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn save_to(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

// Only the fast reader keeps the file to copy rows from.
#[test]
fn a_row_shown_in_a_block_saved_alone_writes_no_height_and_the_others_are_copied() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    excel_file(&path);
    let before = file_xml(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let edited = range("A20:A20");
    book.set_input(SHEET, CellPos::parse_a1("A20").unwrap(), "99")
        .unwrap();
    book.set_rows_hidden(SHEET, edited, true).unwrap();
    book.set_rows_hidden(SHEET, edited, false).unwrap();
    save_to(&book, &path);
    let after = file_xml(&path);
    let twenty = row_tag(&after, 20);
    assert!(!twenty.contains("spans"), "block 2 is rewritten: {after}");
    assert!(!twenty.contains(" ht=\""), "{twenty}");
    assert!(!twenty.contains("customHeight"), "{twenty}");
    assert!(!twenty.contains("hidden"), "{twenty}");
    for row in [3, 5, 7, 38] {
        assert_ne!(row / BLOCK_ROWS, 20 / BLOCK_ROWS);
        assert_eq!(row_tag(&after, row), row_tag(&before, row), "{after}");
    }
}

#[test]
fn rows_with_a_height_in_the_file_keep_it_through_a_filter() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        excel_file(&path);
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.toggle_auto_filter(SHEET, range("A1:A40")).unwrap();
        book.set_column_filter(SHEET, ColIdx::clamped(0), names(&["40"]))
            .unwrap();
        book.clear_filters(SHEET).unwrap();
        save_to(&book, &path);
        let xml = file_xml(&path);
        let auto_fitted = row_tag(&xml, 3);
        assert!(auto_fitted.contains(r#" ht="16""#), "{auto_fitted}");
        assert!(auto_fitted.contains(r#"customHeight="0""#), "{auto_fitted}");
        assert!(
            row_tag(&xml, 7).contains(r#" ht="30" customHeight="1""#),
            "{xml}"
        );
        assert!(row_tag(&xml, 38).contains(r#" ht="16""#), "{xml}");
        for row in [4, 6, 8, 39] {
            let tag = row_tag(&xml, row);
            assert!(
                !tag.contains(" ht=\"") && !tag.contains("customHeight"),
                "{tag}"
            );
        }
        for row in [5, 38] {
            assert!(row_tag(&xml, row).contains(r#"hidden="1""#), "{xml}");
        }
    }
}

#[test]
fn a_row_the_file_hides_without_a_height_has_none_once_shown() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        excel_file(&path);
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_rows_hidden(SHEET, range("A5:A5"), false).unwrap();
        book.set_rows_hidden(SHEET, range("A38:A38"), false)
            .unwrap();
        save_to(&book, &path);
        let xml = file_xml(&path);
        let five = row_tag(&xml, 5);
        assert!(
            !five.contains(" ht=\"") && !five.contains("customHeight"),
            "{five}"
        );
        assert!(!five.contains("hidden"), "{five}");
        let with_height = row_tag(&xml, 38);
        assert!(with_height.contains(r#" ht="16""#), "{with_height}");
        assert!(!with_height.contains("hidden"), "{with_height}");
        book.undo().unwrap();
        book.undo().unwrap();
        assert!(
            book.sizes(SHEET)
                .rows
                .iter()
                .any(|(row, h)| row.get() == 4 && *h == 0.0)
        );
    }
}

#[test]
fn a_new_default_row_height_leaves_the_rows_that_were_shown_without_a_height_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = table();
    filtered_by_x(&mut book);
    book.clear_filters(SHEET).unwrap();
    book.set_rows_hidden(SHEET, range("A3:A4"), true).unwrap();
    book.set_rows_hidden(SHEET, range("A3:A4"), false).unwrap();
    book.set_default_row_height(SHEET, 30.0).unwrap();
    assert!(book.sizes(SHEET).rows.is_empty());
    let xml = saved_xml(&book, &dir.path().join("default.xlsx"));
    for number in 1..=6 {
        let tag = row_tag(&xml, number);
        assert!(
            !tag.contains(" ht=\"") && !tag.contains("customHeight"),
            "{tag}"
        );
    }
}

#[test]
fn a_filter_saved_and_reopened_clears_without_writing_heights() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("filtered.xlsx");
        let mut book = table();
        filtered_by_x(&mut book);
        save_to(&book, &path);
        let filtered = file_xml(&path);
        assert!(
            row_tag(&filtered, 3).contains(r#"hidden="1""#),
            "{filtered}"
        );
        assert!(!filtered.contains(" ht=\""), "{filtered}");
        let mut reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        reopened.clear_filters(SHEET).unwrap();
        save_to(&reopened, &path);
        assert_no_row_has_a_height(&file_xml(&path));
    }
}
