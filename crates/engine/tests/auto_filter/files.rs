// A filter in a file: what Excel writes opens filtered with either reader, and every save
// writes the filter and the rows it hides back.

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{
    Engine, ReaderComparison, SaveTarget, Unsupported, Workbook, XlsxReader, compare_readers,
    open_xlsx_with, save_xlsx, scan_unsupported,
};
use zenkai_types::{CellPos, ColumnCriteria, StyleChange};

use super::{SHEET, col, hidden_rows, pos, range, row, shown};

const SHEET_PART: &str = "xl/worksheets/sheet1.xml";

const STRINGS: &str = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="9" uniqueCount="6"><si><t>Name</t></si><si><t>Qty</t></si><si><t>Total</t></si><si><t>x</t></si><si><t>y</t></si><si><t>z</t></si></sst>"#;

// As Excel writes a sheet filtered to Name = x: the rows it hides marked hidden, and row 9,
// outside the filter, hidden by hand.
pub(super) fn excel_sheet(filter: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetPr filterMode="1"/><dimension ref="A1:E9"/><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/><sheetData><row r="1" spans="1:5"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c><c r="E1"><f>SUBTOTAL(9,C2:C6)</f><v>90</v></c></row><row r="2" spans="1:5"><c r="A2" t="s"><v>3</v></c><c r="B2"><v>1</v></c><c r="C2"><v>10</v></c></row><row r="3" spans="1:5" hidden="1"><c r="A3" t="s"><v>4</v></c><c r="B3"><v>2</v></c><c r="C3"><v>20</v></c></row><row r="4" spans="1:5"><c r="A4" t="s"><v>3</v></c><c r="B4"><v>3</v></c><c r="C4"><v>30</v></c></row><row r="5" spans="1:5" hidden="1"><c r="A5" t="s"><v>5</v></c><c r="B5"><v>4</v></c><c r="C5"><v>40</v></c></row><row r="6" spans="1:5"><c r="A6" t="s"><v>3</v></c><c r="B6"><v>5</v></c><c r="C6"><v>50</v></c></row><row r="9" spans="1:5" hidden="1"><c r="A9"><v>7</v></c></row></sheetData>{filter}<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#
    )
}

const FILTER_DATABASE: &str = r#"<definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">Sheet1!$A$1:$C$6</definedName>"#;

const BY_NAME: &str = r#"<autoFilter ref="A1:C6"><filterColumn colId="0"><filters><filter val="x"/></filters></filterColumn></autoFilter>"#;

// Hides rows 3 and 5 too, by a rule only Excel can edit.
pub(super) const BY_RULE: &str = r#"<autoFilter ref="A1:C6"><filterColumn colId="2"><customFilters and="1"><customFilter operator="notEqual" val="20"/><customFilter operator="notEqual" val="40"/></customFilters></filterColumn></autoFilter>"#;

pub(super) fn xlsx(sheet: &str) -> Vec<u8> {
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#.to_string(),
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_string(),
        ),
        (
            "xl/workbook.xml",
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><definedNames>{FILTER_DATABASE}</definedNames></workbook>"#),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#.to_string(),
        ),
        (
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#.to_string(),
        ),
        ("xl/sharedStrings.xml", STRINGS.to_string()),
        (SHEET_PART, sheet.to_string()),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    for (name, body) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn part_xml(xlsx: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(xlsx)).unwrap();
    let mut xml = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

pub fn sheet_xml(xlsx: &[u8]) -> String {
    part_xml(xlsx, SHEET_PART)
}

pub fn workbook_xml(xlsx: &[u8]) -> String {
    part_xml(xlsx, "xl/workbook.xml")
}

fn row_tag(xml: &str, number: u32) -> &str {
    let start = xml.find(&format!(r#"<row r="{number}""#)).unwrap();
    let end = start + xml[start..].find('>').unwrap();
    &xml[start..=end]
}

pub(super) fn open(dir: &Path, bytes: &[u8], reader: XlsxReader) -> Workbook {
    let path = dir.join("filtered.xlsx");
    std::fs::write(&path, bytes).unwrap();
    let opened = open_xlsx_with(&path, reader).unwrap();
    assert!(opened.fallback.is_none(), "{:?}", opened.fallback);
    assert!(opened.unsupported.is_empty(), "{:?}", opened.unsupported);
    opened.workbook
}

fn saved(book: &Workbook, dir: &Path) -> Vec<u8> {
    let path = dir.join("saved.xlsx");
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
    std::fs::read(&path).unwrap()
}

pub(super) const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

#[test]
fn both_readers_read_a_filtered_sheet_alike() {
    for sheet in [excel_sheet(BY_NAME), excel_sheet(BY_RULE)] {
        let comparison = compare_readers(&xlsx(&sheet));
        assert!(
            matches!(comparison, ReaderComparison::Same),
            "{comparison:?}"
        );
    }
}

#[test]
fn a_sheet_filtered_in_excel_opens_filtered() {
    let dir = tempfile::tempdir().unwrap();
    for reader in READERS {
        let mut book = open(dir.path(), &xlsx(&excel_sheet(BY_NAME)), reader);
        let view = book.auto_filter(SHEET).unwrap();
        assert_eq!(view.range, range("A1:C6"));
        assert_eq!(view.filtered_out, [(row(3), row(3)), (row(5), row(5))]);
        assert_eq!((view.found, view.total), (3, 5));
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        assert_eq!(book.cell(SHEET, pos("E1")).text, "90");
        let names = book.filter_values(SHEET, col('A'), "").unwrap();
        let checks: Vec<(&str, bool)> = names
            .items
            .iter()
            .map(|item| (item.text.as_str(), item.shown))
            .collect();
        assert_eq!(checks, [("x", true), ("y", false), ("z", false)]);

        // Row 9 is outside the filter, so it stays hidden by hand.
        book.clear_filters(SHEET).unwrap();
        assert_eq!(hidden_rows(&book), [9]);
        assert_eq!(book.cell(SHEET, pos("E1")).text, "150");
    }
}

#[test]
fn open_and_save_keep_the_filter_and_the_rows_it_hides() {
    let dir = tempfile::tempdir().unwrap();
    let original = xlsx(&excel_sheet(BY_NAME));
    let book = open(dir.path(), &original, XlsxReader::Fast);
    let copy = saved(&book, dir.path());
    assert_eq!(workbook_xml(&copy), workbook_xml(&original));
    let copied = sheet_xml(&copy);
    let written = sheet_xml(&book.to_xlsx().unwrap());
    for xml in [copied, written] {
        assert!(xml.contains(BY_NAME), "{xml}");
        assert!(xml.contains(r#"<sheetPr filterMode="1"/>"#), "{xml}");
        for number in [3, 5, 9] {
            assert!(row_tag(&xml, number).contains(r#"hidden="1""#), "{xml}");
        }
        assert!(!row_tag(&xml, 4).contains("hidden"), "{xml}");
    }
}

#[test]
fn every_save_after_an_edit_writes_the_filter_as_it_is_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = open(dir.path(), &xlsx(&excel_sheet(BY_NAME)), XlsxReader::Fast);
    book.set_input(SHEET, pos("D2"), "note").unwrap();
    let xml = sheet_xml(&saved(&book, dir.path()));
    assert!(xml.contains(BY_NAME), "{xml}");
    assert!(row_tag(&xml, 3).contains(r#"hidden="1""#), "{xml}");

    book.set_column_filter(SHEET, col('A'), shown(&["y"], false))
        .unwrap();
    let saved_bytes = saved(&book, dir.path());
    let xml = sheet_xml(&saved_bytes);
    assert!(xml.contains(r#"<filter val="y"/>"#), "{xml}");
    assert_eq!(
        workbook_xml(&saved_bytes)
            .matches("_xlnm._FilterDatabase")
            .count(),
        1
    );
    let elsewhere = tempfile::tempdir().unwrap();
    let reopened = open(elsewhere.path(), &saved_bytes, XlsxReader::Fast);
    assert_eq!(hidden_rows(&reopened), [2, 4, 5, 6, 9]);
    assert_eq!(reopened.auto_filter(SHEET), book.auto_filter(SHEET));

    book.clear_filters(SHEET).unwrap();
    let xml = sheet_xml(&saved(&book, dir.path()));
    assert!(xml.contains(r#"<autoFilter ref="A1:C6"/>"#), "{xml}");
    assert!(!xml.contains("filterMode"), "{xml}");

    book.insert_rows(SHEET, row(1), 1).unwrap();
    let book_xml = workbook_xml(&saved(&book, dir.path()));
    assert!(book_xml.contains("Sheet1!$A$2:$C$7"), "{book_xml}");

    book.toggle_auto_filter(SHEET, range("A2:C7")).unwrap();
    let saved_bytes = saved(&book, dir.path());
    let xml = sheet_xml(&saved_bytes);
    assert!(!xml.contains("<autoFilter"), "{xml}");
    assert!(!xml.contains("filterMode"), "{xml}");
    assert!(!workbook_xml(&saved_bytes).contains("_FilterDatabase"));
    assert!(row_tag(&xml, 10).contains(r#"hidden="1""#), "{xml}");
}

#[test]
fn a_rule_only_excel_edits_is_kept_shown_as_custom_and_can_be_cleared() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = open(dir.path(), &xlsx(&excel_sheet(BY_RULE)), reader);
        let view = book.auto_filter(SHEET).unwrap();
        assert_eq!(view.criteria, [(col('C'), ColumnCriteria::Custom)]);
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        assert!(book.filter_values(SHEET, col('C'), "").unwrap().custom);
        let copied = sheet_xml(&saved(&book, dir.path()));
        let written = sheet_xml(&book.to_xlsx().unwrap());
        for xml in [copied, written] {
            assert!(xml.contains(BY_RULE), "{xml}");
        }

        // The rule cannot be read again, so the rows it hid stay hidden when another
        // column is filtered.
        book.set_column_filter(SHEET, col('A'), shown(&["x", "y", "z"], false))
            .unwrap();
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        book.sort_filter(SHEET, col('B'), true).unwrap();
        let qty: Vec<String> = [2, 4, 6]
            .into_iter()
            .map(|number| book.input(SHEET, CellPos::new(row(number), col('B'))))
            .collect();
        assert_eq!(qty, ["5", "3", "1"]);
        assert_eq!(book.input(SHEET, pos("B3")), "2");

        book.clear_filters(SHEET).unwrap();
        assert_eq!(hidden_rows(&book), [9]);
        assert!(book.auto_filter(SHEET).unwrap().criteria.is_empty());
    }
}

#[test]
fn a_filter_written_by_another_program_reads_and_saves_the_same() {
    use rust_xlsxwriter::{FilterCondition, FilterCriteria};
    let dir = tempfile::tempdir().unwrap();
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "Name").unwrap();
    sheet.write_string(0, 1, "Qty").unwrap();
    for (number, (name, qty)) in (1u32..).zip([("x", 1.0), ("y", 2.0), ("x", 3.0), ("z", 4.0)]) {
        sheet.write_string(number, 0, name).unwrap();
        sheet.write_number(number, 1, qty).unwrap();
    }
    sheet.autofilter(0, 0, 4, 1).unwrap();
    sheet
        .filter_column(0, &FilterCondition::new().add_list_filter("x"))
        .unwrap();
    sheet
        .filter_column(
            1,
            &FilterCondition::new().add_custom_filter(FilterCriteria::GreaterThan, 0.5),
        )
        .unwrap();
    let path = dir.path().join("written.xlsx");
    source.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(matches!(compare_readers(&bytes), ReaderComparison::Same));

    let views: Vec<_> = READERS
        .into_iter()
        .map(|reader| {
            let book = open(dir.path(), &bytes, reader);
            assert_eq!(hidden_rows(&book), [3, 5]);
            book.auto_filter(SHEET).unwrap()
        })
        .collect();
    assert_eq!(views[0], views[1]);
    assert_eq!(views[0].range, range("A1:B5"));
    assert!(matches!(
        views[0].criteria.as_slice(),
        [(_, ColumnCriteria::Values(_)), (_, ColumnCriteria::Custom)]
    ));

    let book = open(dir.path(), &bytes, XlsxReader::Fast);
    let elsewhere = tempfile::tempdir().unwrap();
    let reopened = open(elsewhere.path(), &book.to_xlsx().unwrap(), XlsxReader::Fast);
    assert_eq!(reopened.auto_filter(SHEET).as_ref(), Some(&views[0]));
    assert_eq!(hidden_rows(&reopened), [3, 5]);
}

// The rule of BY_RULE with an extension in another namespace, as newer Excel versions add.
const BY_EXTENDED_RULE: &str = concat!(
    r#"<autoFilter ref="A1:C6"><filterColumn colId="2"><customFilters and="1">"#,
    r#"<customFilter operator="notEqual" val="20"/><customFilter operator="notEqual" val="40"/>"#,
    r#"</customFilters><extLst><ext uri="{0E3DA8D3-0E7B-4B5A-9F6C-6E2C1D2B4C77}" "#,
    r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
    r#"<x14:note x14:on="1"/></ext></extLst></filterColumn></autoFilter>"#
);

fn filter_element(xml: &str) -> &str {
    let start = xml.find("<autoFilter").unwrap();
    let end = xml.rfind("</autoFilter>").unwrap() + "</autoFilter>".len();
    &xml[start..end]
}

#[test]
fn a_rule_with_an_extension_in_another_namespace_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    for reader in READERS {
        let book = open(dir.path(), &xlsx(&excel_sheet(BY_EXTENDED_RULE)), reader);
        let view = book.auto_filter(SHEET).unwrap();
        assert_eq!(view.criteria, [(col('C'), ColumnCriteria::Custom)]);
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        let once = book.to_xlsx().unwrap();
        let written = sheet_xml(&once);
        assert!(
            written.contains(concat!(
                r#"<extLst xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
                r#"<ext uri="{0E3DA8D3-0E7B-4B5A-9F6C-6E2C1D2B4C77}"><x14:note x14:on="1"/>"#
            )),
            "{written}"
        );
        let elsewhere = tempfile::tempdir().unwrap();
        let reopened = open(elsewhere.path(), &once, reader);
        assert_eq!(reopened.auto_filter(SHEET), Some(view));
        let twice = sheet_xml(&reopened.to_xlsx().unwrap());
        assert_eq!(filter_element(&twice), filter_element(&written));
    }
}

fn dropped_by_a_save(book: &Workbook, dir: &Path) -> Vec<Unsupported> {
    let snapshot = book
        .save_snapshot(&dir.join("saved.xlsx"), SaveTarget::Document)
        .unwrap();
    snapshot.dropped().to_vec()
}

fn open_damaged(dir: &Path, filter: &str, reader: XlsxReader) -> Workbook {
    let bytes = xlsx(&excel_sheet(filter));
    assert_eq!(
        scan_unsupported(&bytes).unwrap(),
        [Unsupported::DamagedFilter]
    );
    let path = dir.join("damaged.xlsx");
    std::fs::write(&path, &bytes).unwrap();
    let opened = open_xlsx_with(&path, reader).unwrap();
    assert_eq!(opened.unsupported, [Unsupported::DamagedFilter]);
    opened.workbook
}

// BY_NAME with a column outside its range, which the readers drop. The list on Name still
// hides rows 3 and 5, so E1's cached SUBTOTAL stays right and nothing makes a save rewrite
// the sheet.
const DAMAGED_BY_NAME: &str = concat!(
    r#"<autoFilter ref="A1:C6"><filterColumn colId="0"><filters><filter val="x"/></filters>"#,
    r#"</filterColumn><filterColumn colId="9"/></autoFilter>"#
);

#[test]
fn a_filter_the_readers_drop_part_of_is_reported_and_lost_only_with_its_sheet() {
    let dir = tempfile::tempdir().unwrap();
    for reader in READERS {
        let mut book = open_damaged(dir.path(), DAMAGED_BY_NAME, reader);
        assert_eq!(book.auto_filter(SHEET).unwrap().range, range("A1:C6"));
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        assert_eq!(book.cell(SHEET, pos("E1")).text, "90");
        // Only the streaming reader keeps the file's parts for a save to copy.
        let untouched = dropped_by_a_save(&book, dir.path());
        if reader == XlsxReader::Fast {
            assert!(untouched.is_empty(), "{untouched:?}");
        } else {
            assert_eq!(untouched, [Unsupported::DamagedFilter]);
        }
        book.set_column_filter(SHEET, col('A'), shown(&["x", "y"], false))
            .unwrap();
        assert_eq!(
            dropped_by_a_save(&book, dir.path()),
            [Unsupported::DamagedFilter]
        );
    }
}

// Without its only column the filter has no criteria and hides nothing, so rows 3 and 5
// count as hidden by hand, which SUBTOTAL(9) adds. E1's cached 90 is stale, and a sheet
// whose stored values are stale is written again by any save, losing the rest of the filter.
#[test]
fn a_filter_left_without_criteria_is_lost_by_the_save_its_stale_total_forces() {
    let damaged = r#"<autoFilter ref="A1:C6"><filterColumn colId="9"/></autoFilter>"#;
    let dir = tempfile::tempdir().unwrap();
    for reader in READERS {
        let book = open_damaged(dir.path(), damaged, reader);
        assert!(!book.auto_filter(SHEET).unwrap().is_filtering());
        assert_eq!(book.cell(SHEET, pos("E1")).text, "150");
        assert_eq!(
            dropped_by_a_save(&book, dir.path()),
            [Unsupported::DamagedFilter]
        );
    }
}

// Shows Name x and z, and hides Total 40 by a rule only Excel can edit: the list hides row
// 3 and the rule row 5.
const BY_LIST_AND_RULE: &str = concat!(
    r#"<autoFilter ref="A1:C6"><filterColumn colId="0"><filters><filter val="x"/>"#,
    r#"<filter val="z"/></filters></filterColumn><filterColumn colId="2"><customFilters>"#,
    r#"<customFilter operator="notEqual" val="40"/></customFilters></filterColumn></autoFilter>"#
);

#[test]
fn a_row_only_a_list_hid_shows_once_the_list_lets_it_through() {
    let dir = tempfile::tempdir().unwrap();
    for reader in READERS {
        let mut book = open(dir.path(), &xlsx(&excel_sheet(BY_LIST_AND_RULE)), reader);
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        book.set_column_filter(SHEET, col('A'), shown(&["x", "y", "z"], false))
            .unwrap();
        assert_eq!(hidden_rows(&book), [5, 9]);
        book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
            .unwrap();
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        book.set_column_filter(SHEET, col('C'), None).unwrap();
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        book.set_column_filter(SHEET, col('A'), None).unwrap();
        assert_eq!(hidden_rows(&book), [9]);
    }
}

// H1:H2 and F2:G2 are arrays entered with Ctrl+Shift+Enter, which a clear may only take
// whole, so clearing column G or rows 2 and 3 is refused. A dynamic array's spill would not
// be: it spills again. A refused Clear All changes nothing and takes no undo step, so the
// undo after it takes back the edit before it.
#[test]
fn a_refused_clear_all_over_filtered_lines_leaves_the_sheet_and_its_history_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let sheet = excel_sheet(BY_NAME)
        .replace(
            "<v>90</v></c></row>",
            r#"<v>90</v></c><c r="H1"><f t="array" ref="H1:H2">B2:B3</f><v>1</v></c></row>"#,
        )
        .replace(
            r#"<c r="C2"><v>10</v></c></row>"#,
            concat!(
                r#"<c r="C2"><v>10</v></c><c r="F2"><f t="array" ref="F2:G2">B2:C2</f><v>1</v></c>"#,
                r#"<c r="G2"><v>10</v></c><c r="H2"><v>2</v></c></row>"#
            ),
        );
    let mut book = open(dir.path(), &xlsx(&sheet), XlsxReader::Fast);
    assert_eq!(hidden_rows(&book), [3, 5, 9]);
    book.apply_style(SHEET, range("G1:G1048576"), StyleChange::Bold(true))
        .unwrap();
    book.set_input(SHEET, pos("J1"), "before").unwrap();
    for refused in ["G1:G1048576", "A2:XFD3"] {
        assert!(book.clear_all(SHEET, range(refused)).is_err(), "{refused}");
        for (a1, text) in [
            ("H1", "1"),
            ("H2", "2"),
            ("F2", "1"),
            ("G2", "10"),
            ("B2", "1"),
            ("B3", "2"),
        ] {
            assert_eq!(book.cell(SHEET, pos(a1)).text, text, "{a1}");
        }
        for a1 in ["G2", "G3", "G8"] {
            assert!(book.cell(SHEET, pos(a1)).style.bold, "{a1}");
        }
    }
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("J1")), "");
    assert!(book.cell(SHEET, pos("G8")).style.bold);
}
