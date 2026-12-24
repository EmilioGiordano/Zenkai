// A LAMBDA that calls itself without end is an error in its cell, however it gets into the
// workbook, and the cells around it are calculated.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const ENDLESS: &str = "=LET(f,LAMBDA(g,g(g)),f(f))";
const ENDLESS_IN_FILE: &str =
    "_xlfn.LET(_xlpm.f,_xlfn.LAMBDA(_xlpm.g,_xlpm.g(_xlpm.g)),_xlpm.f(_xlpm.f))";
const SUM_IN_FILE: &str = "_xlfn.LET(_xlpm.f,_xlfn.LAMBDA(_xlpm.g,_xlpm.n,IF(_xlpm.n=0,0,_xlpm.n+_xlpm.g(_xlpm.g,_xlpm.n-1))),_xlpm.f(_xlpm.f,A1))";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn text(book: &Workbook, cell: &str) -> String {
    book.cell(SHEET, at(cell)).text
}

fn set(book: &mut Workbook, cell: &str, input: &str) {
    book.set_input(SHEET, at(cell), input).unwrap();
}

// The sum of 1 to what `cell` holds, by a LAMBDA that calls itself that many times.
fn sum_to(cell: &str) -> String {
    format!("=LET(f,LAMBDA(g,n,IF(n=0,0,n+g(g,n-1))),f(f,{cell}))")
}

// A1 holds 1000, B1 to B3 a recursion without end, by itself, by a name and by two, C1 one that
// ends and D1 a formula that reads B1.
fn write_file(path: &Path, cached: bool) {
    let cell = |at: &str, formula: &str, value: &str| {
        let value = if cached { value } else { "" };
        format!(r#"<c r="{at}"><f>{formula}</f>{value}</c>"#)
    };
    let rows = [
        format!(
            r#"<row r="1"><c r="A1"><v>1000</v></c>{}{}{}</row>"#,
            cell("B1", ENDLESS_IN_FILE, "<v>1</v>"),
            cell("C1", SUM_IN_FILE, "<v>500500</v>"),
            cell("D1", "IFERROR(B1,A1)", "<v>1</v>"),
        ),
        format!(r#"<row r="2">{}</row>"#, cell("B2", "again(1)", "<v>1</v>")),
        format!(r#"<row r="3">{}</row>"#, cell("B3", "ping(1)", "<v>1</v>")),
    ]
    .concat();
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows}</sheetData></worksheet>"#
    );
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#,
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
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><definedNames><definedName name="again">_xlfn.LAMBDA(_xlpm.x,again(_xlpm.x))</definedName><definedName name="ping">_xlfn.LAMBDA(_xlpm.x,pong(_xlpm.x)+1)</definedName><definedName name="pong">_xlfn.LAMBDA(_xlpm.x,ping(_xlpm.x)+1)</definedName></definedNames></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet.as_str()),
    ];
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in parts {
        zip.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn assert_file_calculated(book: &Workbook) {
    for cell in ["B1", "B2", "B3"] {
        assert_eq!(text(book, cell), "#NUM!", "{cell}");
    }
    assert_eq!(text(book, "C1"), "500500");
    assert_eq!(text(book, "D1"), "1000");
}

#[test]
fn a_file_with_a_recursion_without_end_opens_and_saves() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        for cached in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("recursion.xlsx");
            write_file(&path, cached);
            let opened = open_xlsx_with(&path, reader).unwrap();
            assert_eq!(opened.fallback, None);
            let mut book = opened.workbook;
            assert_file_calculated(&book);

            set(&mut book, "E1", "=C1+1");
            save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
            let book = open_xlsx_with(&path, reader).unwrap().workbook;
            assert_file_calculated(&book);
            assert_eq!(text(&book, "E1"), "500501");
        }
    }
}

#[test]
fn a_typed_recursion_without_end_is_an_error_until_the_cell_changes() {
    let mut book = Workbook::new_empty().unwrap();
    set(&mut book, "A1", "1000");
    set(&mut book, "C1", "=IFERROR(B1,-1)");
    set(&mut book, "B1", ENDLESS);
    assert_eq!(text(&book, "B1"), "#NUM!");
    assert_eq!(text(&book, "C1"), "-1");

    set(&mut book, "B1", &sum_to("A1"));
    assert_eq!(text(&book, "B1"), "500500");
    assert_eq!(text(&book, "C1"), "500500");
    set(&mut book, "A1", "10");
    assert_eq!(text(&book, "C1"), "55");
    set(&mut book, "A1", "-1");
    assert_eq!(text(&book, "B1"), "#NUM!");
    assert_eq!(text(&book, "C1"), "-1");

    book.undo().unwrap();
    assert_eq!(text(&book, "C1"), "55");
    book.redo().unwrap();
    assert_eq!(text(&book, "C1"), "-1");
}

#[test]
fn a_recursion_without_end_is_pasted_and_filled() {
    let mut book = Workbook::new_empty().unwrap();
    set(&mut book, "A1", ENDLESS);
    set(&mut book, "B1", "=IFERROR(A1,ROW())");
    let copied = book.copy(SHEET, range("A1:B1")).unwrap();
    book.paste(SHEET, at("A2"), &copied, false).unwrap();
    book.fill(SHEET, range("A2:B5"), true).unwrap();
    for row in 1..=5 {
        assert_eq!(text(&book, &format!("A{row}")), "#NUM!");
        assert_eq!(text(&book, &format!("B{row}")), row.to_string());
    }

    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(text(&book, "A2"), "");
    assert_eq!(text(&book, "A1"), "#NUM!");
}
