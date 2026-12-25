// Spec: an array formula fills its whole range when it is opened, also where the file holds no
// cell for part of it, as openpyxl writes it.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Write};

use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const INPUTS: &str = r#"<row r="1"><c r="A1"><v>1</v></c><c r="G1"><f>F11+0</f></c></row><row r="2"><c r="A2"><v>2</v></c><c r="G2"><f>SUM(F10:F12)</f></c></row><row r="3"><c r="A3"><v>3</v></c></row>"#;
const DOUBLED: &str = r#"<f t="array" ref="F10:F12">A1:A3*2</f>"#;

fn file(rows: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{INPUTS}{rows}</sheetData></worksheet>"#
    );
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#,
        ),
        ("xl/worksheets/sheet1.xml", &sheet),
    ];
    for (name, body) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn open(bytes: &[u8], reader: XlsxReader) -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arrays.xlsx");
    std::fs::write(&path, bytes).unwrap();
    open_xlsx_with(&path, reader).unwrap().workbook
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn texts<const N: usize>(book: &Workbook, cells: [&str; N]) -> [String; N] {
    cells.map(|a1| book.cell(SHEET, at(a1)).text)
}

#[test]
fn an_array_formula_fills_the_cells_the_file_leaves_out() {
    let alone = format!(r#"<row r="10"><c r="F10">{DOUBLED}</c></row>"#);
    let files = [
        ("no rows after it", alone.clone()),
        (
            "a later row without its cell",
            format!(r#"{alone}<row r="12"><c r="A12"><v>5</v></c></row>"#),
        ),
        (
            "blank cells",
            format!(r#"{alone}<row r="11"><c r="F11"/></row><row r="12"><c r="F12"/></row>"#),
        ),
    ];
    for (name, rows) in files {
        for reader in READERS {
            let mut book = open(&file(&rows), reader);
            let shown = |book: &Workbook| texts(book, ["F10", "F11", "F12", "G1", "G2"]);
            assert_eq!(shown(&book), ["2", "4", "6", "4", "12"], "{name}");

            book.set_input(SHEET, at("A2"), "10").unwrap();
            assert_eq!(shown(&book), ["2", "20", "6", "20", "28"], "{name}: edited");
            book.undo().unwrap();
            assert_eq!(shown(&book), ["2", "4", "6", "4", "12"], "{name}: undone");

            let saved = open(&book.to_xlsx().unwrap(), reader);
            assert_eq!(shown(&saved), ["2", "4", "6", "4", "12"], "{name}: saved");
            assert_eq!(saved.input(SHEET, at("F10")), book.input(SHEET, at("F10")));
        }
    }
}

#[test]
fn an_array_formula_over_rows_and_columns_fills_the_cells_the_file_leaves_out() {
    let rows = r#"<row r="10"><c r="C10"><f t="array" ref="C10:D11">A1:A2*{1,10}</f></c><c r="E10"><f>D11+0</f></c></row><row r="11"><c r="A11"><v>5</v></c></row>"#;
    for reader in READERS {
        let book = open(&file(rows), reader);
        assert_eq!(
            texts(&book, ["C10", "D10", "C11", "D11", "E10"]),
            ["1", "10", "2", "20", "20"]
        );
    }
}

#[test]
fn an_array_formula_whose_cells_the_file_leaves_out_is_cut_whole() {
    let rows = format!(r#"<row r="10"><c r="F10">{DOUBLED}</c></row>"#);
    for reader in READERS {
        let mut book = open(&file(&rows), reader);
        let copied = book.copy(SHEET, Range::new(at("F10"), at("F12"))).unwrap();
        book.paste(SHEET, at("H10"), &copied, true).unwrap();
        assert_eq!(texts(&book, ["H10", "H11", "H12"]), ["2", "4", "6"]);
        assert_eq!(texts(&book, ["F10", "F11", "F12"]), ["", "", ""]);
        book.undo().unwrap();
        assert_eq!(texts(&book, ["F10", "F11", "F12"]), ["2", "4", "6"]);
    }
}
