#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, Contents, SheetId, ValueKind};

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
