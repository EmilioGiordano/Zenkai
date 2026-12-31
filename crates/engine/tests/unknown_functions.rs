#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{
    Engine, EngineError, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Contents, Range, RowIdx, SheetId, ShownValues, ValueKind};

const COPILOT_CELL: &str =
    r#"<c r="B1" t="str"><f>COPILOT(&quot;x&quot;,A1)</f><v>Summary</v></c>"#;
const BDP_CELL: &str =
    r#"<c r="C1"><f>BDP(&quot;IBM US Equity&quot;,&quot;PX_LAST&quot;)</f><v>185.5</v></c>"#;
const CIQ_CELL: &str =
    r#"<c r="D1" t="e"><f>CIQ(&quot;IBM&quot;,&quot;IQ_REV&quot;)</f><v>#N/A</v></c>"#;
const FLAG_CELL: &str = r#"<c r="E1" t="b"><f>MYFLAG(A1)</f><v>1</v></c>"#;

fn build_xlsx(sheet1_xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet1_xml),
    ];
    for (name, body) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn sheet_xml(dependent_cached: Option<&str>) -> String {
    let dependent = match dependent_cached {
        Some(value) => format!(r#"<c r="F1"><f>C1*2</f><v>{value}</v></c>"#),
        None => r#"<c r="F1"><f>C1*2</f></c>"#.to_string(),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:F1"/><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetData><row r="1"><c r="A1"><v>10</v></c>{COPILOT_CELL}{BDP_CELL}{CIQ_CELL}{FLAG_CELL}{dependent}</row></sheetData></worksheet>"#
    )
}

fn read_sheet1_xml(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name("xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::new();
    file.read_to_string(&mut xml).unwrap();
    xml
}

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn assert_kept_cells(book: &impl Engine) {
    let sheet = SheetId(0);
    assert_eq!(
        book.unknown_functions(),
        &["BDP", "CIQ", "COPILOT", "MYFLAG"]
    );

    let copilot = book.cell(sheet, pos("B1"));
    assert_eq!(copilot.text, "Summary");
    assert_eq!(copilot.kind, ValueKind::Text);
    assert_eq!(book.input(sheet, pos("B1")), "=COPILOT(\"x\",A1)");

    let bdp = book.cell(sheet, pos("C1"));
    assert_eq!(bdp.text, "185.5");
    assert_eq!(bdp.kind, ValueKind::Number);
    assert_eq!(bdp.number, Some(185.5));
    assert_eq!(
        book.input(sheet, pos("C1")),
        "=BDP(\"IBM US Equity\",\"PX_LAST\")"
    );
    let contents = book.contents(sheet).unwrap();
    assert_eq!(contents(pos("C1")), Contents::Number(185.5));

    let ciq = book.cell(sheet, pos("D1"));
    assert_eq!(ciq.text, "#N/A");
    assert_eq!(ciq.kind, ValueKind::Error);
    assert_eq!(book.input(sheet, pos("D1")), "=CIQ(\"IBM\",\"IQ_REV\")");

    let flag = book.cell(sheet, pos("E1"));
    assert_eq!(flag.text, "TRUE");
    assert_eq!(flag.kind, ValueKind::Bool);
    assert_eq!(book.input(sheet, pos("E1")), "=MYFLAG(A1)");

    let dependent = book.cell(sheet, pos("F1"));
    assert_eq!(dependent.text, "371");
    assert_eq!(dependent.kind, ValueKind::Number);
    assert_eq!(dependent.number, Some(371.0));
}

#[test]
fn unknown_functions_keep_cached_values_across_open_save_edit_and_undo() {
    let sheet = SheetId(0);
    let original_sheet = sheet_xml(Some("371"));

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unknown.xlsx");
        std::fs::write(&path, build_xlsx(&original_sheet)).unwrap();

        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let book = opened.workbook;
        assert_kept_cells(&book);

        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved_xml = read_sheet1_xml(&path);
        match reader {
            XlsxReader::Fast => assert_eq!(saved_xml, original_sheet),
            XlsxReader::IronCalc | XlsxReader::Shadow => {
                for expected in [COPILOT_CELL, BDP_CELL, CIQ_CELL, FLAG_CELL] {
                    assert!(saved_xml.contains(expected), "{saved_xml}");
                }
            }
        }

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(sheet, pos("A30"), "7").unwrap();
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved_xml = read_sheet1_xml(&path);
        for expected in [COPILOT_CELL, BDP_CELL, CIQ_CELL, FLAG_CELL] {
            assert!(saved_xml.contains(expected), "{saved_xml}");
        }

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(sheet, pos("A1"), "99").unwrap();
        assert_kept_cells(&book);
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved_xml = read_sheet1_xml(&path);
        for expected in [COPILOT_CELL, BDP_CELL, CIQ_CELL, FLAG_CELL] {
            assert!(saved_xml.contains(expected), "{saved_xml}");
        }

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_kept_cells(&book);

        book.set_input(sheet, pos("C1"), "5").unwrap();
        assert_eq!(book.cell(sheet, pos("C1")).text, "5");
        assert_eq!(book.cell(sheet, pos("F1")).text, "10");

        book.undo().unwrap();
        assert_kept_cells(&book);

        book.set_input(sheet, pos("A1"), "123").unwrap();
        assert_kept_cells(&book);

        book.set_input(sheet, pos("A2"), "=BDP(\"AAPL\",\"PX_LAST\")")
            .unwrap();
        let entered = book.cell(sheet, pos("A2"));
        assert_eq!(entered.text, "#NAME?");
        assert_eq!(entered.kind, ValueKind::Error);
    }
}

#[test]
fn dependent_evaluates_using_cached_unknown_function_number() {
    let sheet = SheetId(0);
    let uncached_dependent = sheet_xml(None);

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dependent.xlsx");
        std::fs::write(&path, build_xlsx(&uncached_dependent)).unwrap();

        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_kept_cells(&book);
        assert_eq!(book.cell(sheet, pos("F1")).number, Some(371.0));
    }
}

fn spill_value(row: u32, column: u32) -> u32 {
    row * 100 + column
}

// A cached spill of BDH two columns wide and nine rows tall at C3, as Excel saves it with the
// add-in, a cached CSE array of BDS at F3:G4, and a SUM over the spill in J1.
fn arrays_sheet_xml() -> String {
    let mut rows = String::new();
    for row in 1..=11u32 {
        rows.push_str(&format!(r#"<row r="{row}">"#));
        if row == 1 {
            rows.push_str(r#"<c r="A1"><v>7</v></c><c r="J1"><f>SUM(C3:D11)</f><v>0</v></c>"#);
        }
        if (3..=11).contains(&row) {
            for (column, letter) in [(3, 'C'), (4, 'D')] {
                let value = spill_value(row, column);
                if (row, column) == (3, 3) {
                    rows.push_str(&format!(
                        r#"<c r="C3" cm="1"><f t="array" ref="C3:D11">BDH(A1,&quot;PX_LAST&quot;)</f><v>{value}</v></c>"#
                    ));
                } else {
                    rows.push_str(&format!(r#"<c r="{letter}{row}"><v>{value}</v></c>"#));
                }
            }
        }
        match row {
            3 => rows.push_str(
                r#"<c r="F3" t="str"><f t="array" ref="F3:G4">BDS(A1,&quot;TOP&quot;)</f><v>top</v></c><c r="G3" t="str"><v>b</v></c>"#,
            ),
            4 => rows.push_str(r#"<c r="F4" t="str"><v>c</v></c><c r="G4" t="str"><v>d</v></c>"#),
            _ => {}
        }
        rows.push_str("</row>");
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:J11"/><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetData>{rows}</sheetData></worksheet>"#
    )
}

// Both arrays with every kept value, the spill anchored at `spill` and the CSE array at `cse`.
fn assert_arrays_at(book: &impl Engine, spill: CellPos, cse: CellPos) {
    let sheet = SheetId(0);
    for row in 0..9u32 {
        for column in 0..2u16 {
            let at = CellPos::new(
                spill.row.offset(i64::from(row)),
                spill.col.offset(i64::from(column)),
            );
            let kept = spill_value(row + 3, u32::from(column) + 3);
            assert_eq!(book.cell(sheet, at).text, kept.to_string(), "{at}");
        }
    }
    for (index, text) in ["top", "b", "c", "d"].into_iter().enumerate() {
        let at = CellPos::new(
            cse.row.offset(index as i64 / 2),
            cse.col.offset(index as i64 % 2),
        );
        assert_eq!(book.cell(sheet, at).text, text, "{at}");
    }
}

fn open_arrays(reader: XlsxReader) -> (tempfile::TempDir, std::path::PathBuf, Workbook) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arrays.xlsx");
    std::fs::write(&path, build_xlsx(&arrays_sheet_xml())).unwrap();
    let book = open_xlsx_with(&path, reader).unwrap().workbook;
    assert_arrays_at(&book, pos("C3"), pos("F3"));
    (dir, path, book)
}

#[test]
fn cached_arrays_move_whole_when_rows_and_columns_are_inserted_and_save_their_ranges() {
    let sheet = SheetId(0);
    let total: u32 = (3..=11)
        .flat_map(|row| [3, 4].map(|column| spill_value(row, column)))
        .sum();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let (_dir, path, mut book) = open_arrays(reader);
        assert_eq!(book.cell(sheet, pos("J1")).text, total.to_string());

        book.insert_rows(sheet, RowIdx::clamped(0), 1).unwrap();
        assert_arrays_at(&book, pos("C4"), pos("F4"));
        assert_eq!(book.cell(sheet, pos("J2")).text, total.to_string());
        book.undo().unwrap();
        assert_arrays_at(&book, pos("C3"), pos("F3"));
        book.redo().unwrap();
        assert_arrays_at(&book, pos("C4"), pos("F4"));

        book.insert_columns(sheet, ColIdx::clamped(0), 1).unwrap();
        assert_arrays_at(&book, pos("D4"), pos("G4"));
        assert_eq!(book.input(sheet, pos("D4")), "=BDH(B2,\"PX_LAST\")");
        assert_eq!(book.cell(sheet, pos("K2")).text, total.to_string());

        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        for expected in [
            r#"<c r="D4" cm="1"><f t="array" ref="D4:E12">BDH(B2,&quot;PX_LAST&quot;)</f><v>303</v></c>"#,
            r#"<c r="E12"><v>1104</v></c>"#,
            r#"<f t="array" ref="G4:H5">BDS(B2,&quot;TOP&quot;)</f><v>top</v></c>"#,
        ] {
            assert!(saved.contains(expected), "{expected} in {saved}");
        }
        // A CSE array has no cm, as Excel writes it.
        assert!(
            saved.contains(r#"<c r="G4" t="str"><f t="array""#),
            "{saved}"
        );

        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_arrays_at(&reopened, pos("D4"), pos("G4"));
    }
}

#[test]
fn typing_into_a_cached_array_is_refused_but_over_its_anchor_replaces_it_until_undone() {
    let sheet = SheetId(0);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let (_dir, _path, mut book) = open_arrays(reader);
        // As Excel: "You can't change part of an array."
        assert!(book.set_input(sheet, pos("D5"), "1").is_err());
        assert!(book.set_input(sheet, pos("G4"), "1").is_err());
        let column = vec![vec!["1".to_string()]; 3];
        assert!(book.set_inputs(sheet, pos("C10"), &column).is_err());
        assert_arrays_at(&book, pos("C3"), pos("F3"));

        book.set_input(sheet, pos("C3"), "5").unwrap();
        assert_eq!(book.cell(sheet, pos("D11")).text, "");
        assert_eq!(book.cell(sheet, pos("J1")).text, "5");
        book.undo().unwrap();
        assert_arrays_at(&book, pos("C3"), pos("F3"));
        assert_eq!(book.input(sheet, pos("C3")), "=BDH(A1,\"PX_LAST\")");
        book.redo().unwrap();
        assert_eq!(book.cell(sheet, pos("C3")).text, "5");
        assert_eq!(book.cell(sheet, pos("D11")).text, "");
    }
}

#[test]
fn sorting_moves_cells_that_keep_a_cached_value_and_refuses_cached_arrays() {
    let sheet = SheetId(0);
    let data: String = [
        ("3", r#"<c r="B1"><f>BDP(A1)</f><v>30</v></c>"#),
        ("1", r#"<c r="B2"><f>BDP(A2)</f><v>10</v></c>"#),
        ("2", r#"<c r="B3"><v>20</v></c>"#),
    ]
    .iter()
    .enumerate()
    .map(|(index, (key, cell))| {
        let row = index + 1;
        format!(r#"<row r="{row}"><c r="A{row}"><v>{key}</v></c>{cell}</row>"#)
    })
    .collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B3"/><sheetData>{data}</sheetData></worksheet>"#
    );
    let column = |book: &Workbook, letter: &str| {
        (1..=3)
            .map(|row| book.cell(sheet, pos(&format!("{letter}{row}"))).text)
            .collect::<Vec<_>>()
    };
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sort.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        let range = Range::new(pos("A1"), pos("B3"));

        book.sort(sheet, range, ColIdx::clamped(0), false).unwrap();
        assert_eq!(column(&book, "A"), ["1", "2", "3"]);
        assert_eq!(column(&book, "B"), ["10", "20", "30"]);
        assert_eq!(book.input(sheet, pos("B1")), "=BDP(A1)");
        assert_eq!(book.input(sheet, pos("B3")), "=BDP(A3)");
        // Still kept: a new key leaves the value alone.
        book.set_input(sheet, pos("A1"), "9").unwrap();
        assert_eq!(book.cell(sheet, pos("B1")).text, "10");

        book.undo().unwrap();
        book.undo().unwrap();
        assert_eq!(column(&book, "B"), ["30", "10", "20"]);
        book.redo().unwrap();
        assert_eq!(column(&book, "B"), ["10", "20", "30"]);
    }
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let (_dir, _path, mut book) = open_arrays(reader);
        let range = Range::new(pos("C3"), pos("D11"));
        assert!(book.sort(sheet, range, ColIdx::clamped(3), true).is_err());
        assert_arrays_at(&book, pos("C3"), pos("F3"));
    }
}

#[test]
fn a_filtered_sort_moves_cells_that_keep_a_cached_value_and_leaves_hidden_rows_put() {
    let sheet = SheetId(0);
    let data: String = [
        ("9", r#"<c r="B1"><v>9</v></c>"#),
        ("3", r#"<c r="B2"><f>BDP(A2)</f><v>30</v></c>"#),
        ("1", r#"<c r="B3"><f>BDP(A3)</f><v>10</v></c>"#),
        ("2", r#"<c r="B4"><f>BDP(A4)</f><v>20</v></c>"#),
        ("0", r#"<c r="B5"><f>BDP(A5)</f><v>5</v></c>"#),
    ]
    .iter()
    .enumerate()
    .map(|(index, (key, cell))| {
        let row = index + 1;
        format!(r#"<row r="{row}"><c r="A{row}"><v>{key}</v></c>{cell}</row>"#)
    })
    .collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B5"/><sheetData>{data}</sheetData></worksheet>"#
    );
    let column = |book: &Workbook, letter: &str| {
        (2..=5)
            .map(|row| book.cell(sheet, pos(&format!("{letter}{row}"))).text)
            .collect::<Vec<_>>()
    };
    let hidden = |book: &Workbook| {
        let mut rows: Vec<u32> = book
            .sizes(sheet)
            .rows
            .iter()
            .filter(|(_, height)| *height == 0.0)
            .map(|(row, _)| row.get() + 1)
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    };
    let key = ColIdx::clamped(0);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("filtered-sort.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.toggle_auto_filter(sheet, Range::new(pos("A1"), pos("B5")))
            .unwrap();
        let shown = ["3", "1", "0"].map(str::to_string).to_vec();
        book.set_column_filter(
            sheet,
            key,
            Some(ShownValues {
                values: shown,
                blanks: false,
            }),
        )
        .unwrap();
        assert_eq!(hidden(&book), [4]);
        assert_eq!(column(&book, "A"), ["3", "1", "2", "0"]);
        assert_eq!(column(&book, "B"), ["30", "10", "20", "5"]);

        // Row 4 is hidden: it keeps its key and its cached value, and the shown rows' cached
        // values travel with their keys.
        let sorted = |book: &Workbook| {
            assert_eq!(column(book, "A"), ["0", "1", "2", "3"]);
            assert_eq!(column(book, "B"), ["5", "10", "20", "30"]);
            assert_eq!(book.input(sheet, pos("B2")), "=BDP(A2)");
            assert_eq!(book.input(sheet, pos("B4")), "=BDP(A4)");
            assert_eq!(book.input(sheet, pos("B5")), "=BDP(A5)");
            assert_eq!(hidden(book), [4]);
        };
        let original = |book: &Workbook| {
            assert_eq!(column(book, "A"), ["3", "1", "2", "0"]);
            assert_eq!(column(book, "B"), ["30", "10", "20", "5"]);
            assert_eq!(hidden(book), [4]);
        };

        book.sort_filter(sheet, key, false).unwrap();
        sorted(&book);
        book.undo().unwrap();
        original(&book);
        book.redo().unwrap();
        sorted(&book);
        book.undo().unwrap();
        original(&book);

        book.sort(sheet, Range::new(pos("A2"), pos("B5")), key, false)
            .unwrap();
        sorted(&book);
        book.undo().unwrap();
        original(&book);
    }
}

// Rows in two more blocks of 16, so an edit in the first block alone is few enough for the
// save to rewrite that block in place, and edits in all three rewrite the sheet whole.
const FAR_ROWS: &str =
    r#"<row r="40"><c r="A40"><v>40</v></c></row><row r="80"><c r="A80"><v>80</v></c></row>"#;

fn edit_every_block(book: &mut Workbook, value: &str) {
    for cell in ["A1", "A40", "A80"] {
        book.set_input(SheetId(0), pos(cell), value).unwrap();
    }
}

#[test]
fn cached_values_read_as_errors_are_written_back_as_the_file_wrote_them() {
    let sheet = SheetId(0);
    let getting_data = r#"<c r="B1" t="e"><f>BDP(A1)</f><v>#GETTING_DATA</v></c>"#;
    let calc = r#"<c r="C1" t="e" vm="1"><f>BDQ(A1)</f><v>#VALUE!</v></c>"#;
    let calc_without_index = r#"<c r="C1" t="e"><f>BDQ(A1)</f><v>#VALUE!</v></c>"#;
    let date = r#"<c r="D1" t="d"><f>BDT(A1)</f><v>2024-01-31T00:00:00</v></c>"#;
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:D80"/><sheetData><row r="1"><c r="A1"><v>10</v></c>{getting_data}{calc}{date}</row><row r="2"><c r="A2"><v>1</v></c></row>{FAR_ROWS}</sheetData></worksheet>"#
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("errors.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let mut book = opened.workbook;
        assert_eq!(book.unknown_functions(), &["BDP", "BDQ", "BDT"]);

        book.set_input(sheet, pos("A2"), "7").unwrap();
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(r#"<c r="A2"><v>7</v></c>"#), "{saved}");
        let calc_as_saved = match reader {
            // The streaming reader remembers the file's parts, so the edit rewrites its block
            // in place, beside the file's own metadata part: the sheet keeps its missing views.
            XlsxReader::Fast => {
                assert!(!saved.contains("<sheetViews>"), "{saved}");
                calc
            }
            // IronCalc's reader remembers no parts to copy, so every save writes the whole
            // package with IronCalc's metadata part, which the index does not point into.
            XlsxReader::IronCalc | XlsxReader::Shadow => calc_without_index,
        };
        for expected in [getting_data, calc_as_saved, date] {
            assert!(saved.contains(expected), "{expected} in {saved}");
        }

        // Every block changed: the streaming reader's save writes the sheet whole, still into
        // the file and beside its metadata part.
        edit_every_block(&mut book, "5");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains("<sheetViews>"), "{saved}");
        assert!(saved.contains(r#"<c r="A80"><v>5</v></c>"#), "{saved}");
        for expected in [getting_data, calc_as_saved, date] {
            assert!(saved.contains(expected), "{expected} in {saved}");
        }

        // Another kind of file makes the save write every part, with a metadata part of its own.
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        let path = path.with_extension("xlsm");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        for expected in [getting_data, calc_without_index, date] {
            assert!(saved.contains(expected), "{expected} in {saved}");
        }
        assert!(!saved.contains("vm="), "{saved}");
    }
}

// A reference to a table the file does not have, and several specifiers at once, which
// IronCalc cannot parse, with the values Excel cached for them.
const UNPARSED_CELLS: [&str; 4] = [
    r#"<c r="B1"><f>Missing[Qty]</f><v>42</v></c>"#,
    r#"<c r="C1" t="str"><f>Sales[[#Data],[#Totals],[Qty]]</f><v>total</v></c>"#,
    r#"<c r="D1" t="b"><f>Missing[Flag]</f><v>1</v></c>"#,
    r#"<c r="E1" t="e"><f>Missing[Rate]</f><v>#DIV/0!</v></c>"#,
];

fn assert_unparsed_cells_kept(book: &Workbook) {
    let sheet = SheetId(0);
    assert!(book.unknown_functions().is_empty());
    assert_eq!(book.unparsed_formulas(), 4);
    for (cell, text, kind, input) in [
        ("B1", "42", ValueKind::Number, "=Missing[Qty]"),
        (
            "C1",
            "total",
            ValueKind::Text,
            "=Sales[[#Data],[#Totals],[Qty]]",
        ),
        ("D1", "TRUE", ValueKind::Bool, "=Missing[Flag]"),
        ("E1", "#DIV/0!", ValueKind::Error, "=Missing[Rate]"),
    ] {
        let shown = book.cell(sheet, pos(cell));
        assert_eq!(shown.text, text, "{cell}");
        assert_eq!(shown.kind, kind, "{cell}");
        assert_eq!(book.input(sheet, pos(cell)), input, "{cell}");
    }
    // A dependent reads the kept value, as Excel computed it.
    assert_eq!(book.cell(sheet, pos("F1")).number, Some(84.0));
}

#[test]
fn formulas_that_do_not_parse_save_their_cached_values_unchanged() {
    let sheet = SheetId(0);
    let cells = UNPARSED_CELLS.concat();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:F80"/><sheetData><row r="1"><c r="A1"><v>10</v></c>{cells}<c r="F1"><f>B1*2</f><v>84</v></c></row>{FAR_ROWS}</sheetData></worksheet>"#
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unparsed.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();

        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let mut book = opened.workbook;
        assert_unparsed_cells_kept(&book);

        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        match reader {
            XlsxReader::Fast => assert_eq!(saved, xml),
            XlsxReader::IronCalc | XlsxReader::Shadow => {
                for expected in UNPARSED_CELLS {
                    assert!(saved.contains(expected), "{expected} in {saved}");
                }
            }
        }

        // Every block changed, so every reader writes the sheet whole.
        edit_every_block(&mut book, "5");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(r#"<c r="A80"><v>5</v></c>"#), "{saved}");
        for expected in UNPARSED_CELLS {
            assert!(saved.contains(expected), "{expected} in {saved}");
        }

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_unparsed_cells_kept(&book);
        book.set_input(sheet, pos("B1"), "5").unwrap();
        assert_eq!(book.cell(sheet, pos("F1")).number, Some(10.0));
        book.undo().unwrap();
        assert_unparsed_cells_kept(&book);
    }
}

#[test]
fn a_files_formula_with_text_left_over_keeps_its_text_and_value() {
    let sheet = SheetId(0);
    let cell = r#"<c r="B1"><f>C1:C2 C2:C3</f><v>3</v></c>"#;
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:C80"/><sheetData><row r="1"><c r="A1"><v>10</v></c>{cell}</row><row r="2"><c r="C2"><v>3</v></c></row>{FAR_ROWS}</sheetData></worksheet>"#
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("intersection.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(book.unparsed_formulas(), 1);
        edit_every_block(&mut book, "5");
        book.rename_sheet(sheet, "Data").unwrap();
        assert_eq!(book.input(sheet, pos("B1")), "=C1:C2 C2:C3");
        assert_eq!(book.cell(sheet, pos("B1")).number, Some(3.0));
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(cell), "{saved}");
    }
}

// The first cell of the shared formula is in the block the edit writes again and the others in
// one that is copied, where they would be left without a formula.
#[test]
fn a_files_shared_formula_that_does_not_parse_is_saved_in_full_in_each_cell() {
    let sheet = SheetId(0);
    let filler: String = (3..=600)
        .map(|row| format!(r#"<row r="{row}"><c r="A{row}"><v>{row}</v></c></row>"#))
        .collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B602"/><sheetData><row r="1"><c r="A1"><v>10</v></c></row><row r="2"><c r="B2"><f t="shared" ref="B2:B602" si="0">$A$1+Missing[Qty]</f><v>7</v></c></row>{filler}<row r="601"><c r="B601"><f t="shared" si="0"/><v>8</v></c></row><row r="602"><c r="B602"><f t="shared" si="0"/><v>9</v></c></row></sheetData></worksheet>"#
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(sheet, pos("A1"), "11").unwrap();
        let first = save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap());
        match reader {
            // The row copy gives up on the shared formula and the app saves again, whole.
            XlsxReader::Fast => {
                assert!(
                    matches!(first, Err(EngineError::RowsNotCopied { .. })),
                    "{first:?}"
                );
                save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
            }
            XlsxReader::IronCalc | XlsxReader::Shadow => {
                first.unwrap();
            }
        }
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(r#"<c r="A1"><v>11</v></c>"#), "{saved}");
        for (cell, value) in [("B2", 7), ("B601", 8), ("B602", 9)] {
            let full = format!(r#"<c r="{cell}"><f>$A$1+Missing[Qty]</f><v>{value}</v></c>"#);
            assert!(saved.contains(&full), "{full}");
        }
        assert!(!saved.contains(r#"t="shared""#));
    }
}

#[test]
fn formulas_that_do_not_parse_are_never_saved_as_a_shared_formula() {
    let sheet = SheetId(0);
    let cells = [
        r#"<c r="B2"><f>A1+Missing[Qty]</f><v>7</v></c>"#,
        r#"<c r="B3"><f>A1+Missing[Qty]</f><v>8</v></c>"#,
    ];
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B80"/><sheetData><row r="1"><c r="A1"><v>10</v></c></row><row r="2">{}</row><row r="3">{}</row>{FAR_ROWS}</sheetData></worksheet>"#,
        cells[0], cells[1]
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unparsed_run.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();

        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        // Every block changed, so the sheet is written whole and its formulas are grouped afresh.
        edit_every_block(&mut book, "5");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        for expected in cells {
            assert!(saved.contains(expected), "{expected} in {saved}");
        }
        assert!(!saved.contains(r#"t="shared""#), "{saved}");

        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        for (cell, number) in [("B2", 7.0), ("B3", 8.0)] {
            assert_eq!(book.input(sheet, pos(cell)), "=A1+Missing[Qty]", "{cell}");
            assert_eq!(book.cell(sheet, pos(cell)).number, Some(number), "{cell}");
        }
    }
}

#[test]
fn no_save_after_one_that_wrote_its_own_metadata_part_writes_a_value_metadata_index() {
    let sheet = SheetId(0);
    let calc = r#"<c r="B1" t="e" vm="1"><f>BDQ(A1)</f><v>#VALUE!</v></c>"#;
    let dropped = r#"<c r="B1" t="e"><f>BDQ(A1)</f><v>#VALUE!</v></c>"#;
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B80"/><sheetData><row r="1"><c r="A1"><v>10</v></c>{calc}</row>{FAR_ROWS}</sheetData></worksheet>"#
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.xlsx");
        std::fs::write(&path, build_xlsx(&xml)).unwrap();
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;

        // Another kind of file makes the save write every part, IronCalc's metadata part among them.
        let path = path.with_extension("xlsm");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(dropped), "{saved}");

        // The model still holds the index, but the file no longer holds the part it was for.
        // With the streaming reader this save copies from the file the last one wrote and
        // rewrites the first block in place, and the next one the whole sheet.
        book.set_input(sheet, pos("A1"), "11").unwrap();
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(r#"<c r="A1"><v>11</v></c>"#), "{saved}");
        assert!(saved.contains(dropped), "{saved}");
        assert!(!saved.contains("vm="), "{saved}");
        edit_every_block(&mut book, "11");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        assert!(saved.contains(r#"<c r="A80"><v>11</v></c>"#), "{saved}");
        assert!(saved.contains(dropped), "{saved}");
        assert!(!saved.contains("vm="), "{saved}");

        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(reopened.unknown_functions(), &["BDQ"]);
        assert_eq!(reopened.cell(sheet, pos("A1")).text, "11");
        assert_eq!(reopened.cell(sheet, pos("B1")).text, "#VALUE!");
        assert_eq!(reopened.input(sheet, pos("B1")), "=BDQ(A1)");
    }
}

// The cells that follow the first one of a shared formula hold no text of their own.
#[test]
fn a_shared_formula_that_does_not_parse_follows_each_cell() {
    let sheet = SheetId(0);
    let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:D3"/><sheetData><row r="1"><c r="A1"><v>1</v></c><c r="D1"><f t="shared" ref="D1:D3" si="1">SUM((A1,$A$1))&amp;"A1"</f><v>2</v></c></row><row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" ref="B2:C3" si="0">A2+Missing[Qty]</f><v>7</v></c><c r="C2"><f t="shared" si="0"/><v>9</v></c><c r="D2"><f t="shared" si="1"/><v>3</v></c></row><row r="3"><c r="A3"><v>3</v></c><c r="B3"><f t="shared" si="0"/><v>8</v></c><c r="D3"><f t="shared" si="1"/><v>4</v></c></row></sheetData></worksheet>"#;
    let expected = [
        ("D1", "SUM((A1,$A$1))&\"A1\"", "2"),
        ("B2", "A2+Missing[Qty]", "7"),
        ("C2", "B2+Missing[Qty]", "9"),
        ("D2", "SUM((A2,$A$1))&\"A1\"", "3"),
        ("B3", "A3+Missing[Qty]", "8"),
        ("D3", "SUM((A3,$A$1))&\"A1\"", "4"),
    ];
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.xlsx");
        std::fs::write(&path, build_xlsx(xml)).unwrap();
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let book = opened.workbook;
        for (cell, formula, _) in expected {
            assert_eq!(
                book.input(sheet, pos(cell)),
                format!("={formula}"),
                "{cell}"
            );
        }

        // Another kind of file makes the save write every part.
        let path = path.with_extension("xlsm");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        let saved = read_sheet1_xml(&path);
        for (cell, formula, value) in expected {
            let formula = formula.replace('&', "&amp;").replace('"', "&quot;");
            let written = format!(r#"<c r="{cell}"><f>{formula}</f><v>{value}</v></c>"#);
            assert!(saved.contains(&written), "{written} in {saved}");
        }
    }
}

fn sheet_of(rows: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#
    )
}

#[test]
fn a_shared_formula_number_used_again_starts_another_group() {
    let xml = sheet_of(
        r#"<row r="1"><c r="B1"><f t="shared" ref="B1:B2" si="0">A1+Missing[Qty]</f></c></row><row r="2"><c r="B2"><f t="shared" si="0"/></c></row><row r="5"><c r="B5"><f t="shared" ref="B5:B6" si="0">C5*2</f></c></row><row r="6"><c r="B6"><f t="shared" si="0"/></c></row>"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("again.xlsx");
    std::fs::write(&path, build_xlsx(&xml)).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        for (cell, formula) in [
            ("B1", "=A1+Missing[Qty]"),
            ("B2", "=A2+Missing[Qty]"),
            ("B5", "=C5*2"),
            ("B6", "=C6*2"),
        ] {
            assert_eq!(book.input(SheetId(0), pos(cell)), formula, "{cell}");
        }
    }
}

#[test]
fn a_shared_formula_whose_first_cell_comes_later_moves_no_other() {
    let xml = sheet_of(
        r#"<row r="1"><c r="A1"><f t="shared" si="0"/></c><c r="B1"><f>1+1</f></c><c r="C1"><f>2+2</f></c></row><row r="2"><c r="A2"><f t="shared" ref="A1:A2" si="0">D2*2</f></c><c r="B2"><f>3+3</f></c></row>"#,
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("later.xlsx");
    std::fs::write(&path, build_xlsx(&xml)).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        for (cell, formula) in [
            ("A1", "=D1*2"),
            ("B1", "=1+1"),
            ("C1", "=2+2"),
            ("A2", "=D2*2"),
            ("B2", "=3+3"),
        ] {
            assert_eq!(book.input(SheetId(0), pos(cell)), formula, "{cell}");
        }
    }
}

// A save would write it, and the file would not open again.
#[test]
fn a_shared_formula_too_long_for_one_of_its_cells_is_refused() {
    let long = "A1+".repeat(2_700);
    let xml = sheet_of(&format!(
        r#"<row r="1"><c r="B1"><f t="shared" ref="B1:B100" si="0">{long}</f></c></row><row r="100"><c r="B100"><f t="shared" si="0"/></c></row>"#
    ));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.xlsx");
    std::fs::write(&path, build_xlsx(&xml)).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let refused = open_xlsx_with(&path, reader).err().unwrap();
        assert!(refused.to_string().contains("8192"), "{refused}");
    }
}
