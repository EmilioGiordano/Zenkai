// Excel evaluates some arguments as arrays in a plain formula too, SUMPRODUCT's among them, so
// a file's formulas keep their ranges whole there and are saved as the same plain formulas.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const READERS: [XlsxReader; 2] = [XlsxReader::IronCalc, XlsxReader::Fast];

const VALUES: [(&str, f64); 9] = [
    ("A1", 1.0),
    ("A2", -2.0),
    ("A3", 3.0),
    ("B1", 10.0),
    ("B2", 20.0),
    ("B3", 30.0),
    ("D1", 1.0),
    ("D2", 400.0),
    ("D3", 800.0),
];

// Cell, formula of the file and value. The first is computed by Excel 2021.
const WHOLE: [(&str, &str, &str); 10] = [
    ("C1", "SUMPRODUCT(ABS(A1:A3))", "6"),
    ("C2", "SUMPRODUCT((ABS(A1:A3)=1)*B1:B3)", "10"),
    ("C3", "SUMPRODUCT(YEAR(D1:D3))", "5703"),
    ("C4", "SUM(IF($A$1=1,A1:A3,B1:B3))", "2"),
    ("C5", "MAX(INDEX(ABS(A1:A3),0))", "3"),
    ("C7", "LOOKUP(2,ABS(A1:A3),B1:B3)", "20"),
    ("C8", "ROWS(ABS(A1:A3))", "3"),
    ("C9", "SUMXMY2(ABS(A1:A3),A1:A3)", "16"),
    ("C10", "SUMPRODUCT(0-(ABS((A1:A3))))", "-6"),
    ("C11", "SUM(SUMPRODUCT(ABS(A1:A3)),1)", "7"),
];

// Cell, formula of the file, how it is shown and value. The first is computed by Excel 2021.
const INTERSECTED: [(&str, &str, &str, &str); 9] = [
    ("E2", "SUM(ABS(A1:A3))", "=SUM(ABS(@A1:A3))", "2"),
    ("F2", "-A1:A3", "=-@A1:A3", "2"),
    ("C6", "INDEX(ABS(A1:A3),2)", "=@INDEX(ABS(A1:A3),2)", "2"),
    ("G9", "INDEX(ABS(A1:A3),0)", "=@INDEX(ABS(A1:A3),0)", "1"),
    ("G3", "SUM(A1:A3*B1:B3)", "=SUM(@A1:A3*@B1:B3)", "90"),
    ("G5", "SUM(A1:A3*B1:B3)", "=SUM(@A1:A3*@B1:B3)", "#VALUE!"),
    (
        "G1",
        "SUMPRODUCT(IF(A1:A3>0,A1:A3,0))",
        "=SUMPRODUCT(IF(@A1:A3>0,A1:A3,0))",
        "2",
    ),
    (
        "G2",
        "SUMPRODUCT(IF(A1:A3>0,A1:A3,0))",
        "=SUMPRODUCT(IF(@A1:A3>0,A1:A3,0))",
        "0",
    ),
    (
        "F3",
        "SUMPRODUCT(B1:B3*SUM(ABS(A1:A3)))",
        "=SUMPRODUCT(B1:B3*SUM(ABS(@A1:A3)))",
        "180",
    ),
];

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn row_col(text: &str) -> (u32, u16) {
    let pos = at(text);
    (pos.row.get(), pos.col.get())
}

fn write_source(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (cell, value) in VALUES {
        let (row, col) = row_col(cell);
        sheet.write_number(row, col, value).unwrap();
    }
    let plain = WHOLE
        .iter()
        .map(|(cell, formula, value)| (cell, formula, value))
        .chain(
            INTERSECTED
                .iter()
                .map(|(cell, f, _, value)| (cell, f, value)),
        );
    for (cell, formula, value) in plain {
        let (row, col) = row_col(cell);
        let formula = Formula::new(format!("={formula}")).set_result(*value);
        sheet.write_formula(row, col, formula).unwrap();
    }
    let dynamic = Formula::new("=SUM(ABS(A1:A3))").set_result("6");
    sheet.write_dynamic_formula(0, 7, dynamic).unwrap();
    book.save(path).unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn sheet_xml(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut xml = String::new();
    archive
        .by_name(SHEET_PART)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

// What a cell holds from its formula tag on, with its attributes, as Excel reads it back.
fn formula_of(xml: &str, cell: &str) -> String {
    let start = xml.find(&format!("<c r=\"{cell}\"")).unwrap();
    let element = &xml[start..start + xml[start..].find("</c>").unwrap()];
    let from = element.find("<f").unwrap();
    let to = element.find("</f>").unwrap();
    element[from..to].replace("&gt;", ">")
}

fn assert_plain_formulas(xml: &str) {
    let whole = WHOLE.iter().map(|(cell, formula, _)| (cell, formula));
    let intersected = INTERSECTED
        .iter()
        .map(|(cell, formula, ..)| (cell, formula));
    for (cell, formula) in whole.chain(intersected) {
        assert_eq!(formula_of(xml, cell), format!("<f>{formula}"), "{cell}");
    }
    let dynamic = formula_of(xml, "H1");
    assert!(dynamic.contains("t=\"array\""), "{dynamic}");
    assert!(dynamic.ends_with(">SUM(ABS(A1:A3))"), "{dynamic}");
}

fn assert_shown(book: &Workbook) {
    for (cell, formula, value) in WHOLE {
        assert_eq!(book.cell(SHEET, at(cell)).text, value, "{cell} {formula}");
        assert_eq!(book.input(SHEET, at(cell)), format!("={formula}"));
    }
    for (cell, formula, input, value) in INTERSECTED {
        assert_eq!(book.cell(SHEET, at(cell)).text, value, "{cell} {formula}");
        assert_eq!(book.input(SHEET, at(cell)), input);
    }
    assert_eq!(book.cell(SHEET, at("H1")).text, "6");
}

#[test]
fn both_readers_keep_the_ranges_of_array_arguments_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    write_source(&path);
    for reader in READERS {
        assert_shown(&open(&path, reader));
    }
}

#[test]
fn a_save_writes_the_same_plain_formulas() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source);
    assert_plain_formulas(&sheet_xml(&source));
    for reader in READERS {
        let mut book = open(&source, reader);
        let untouched = dir.path().join("untouched.xlsx");
        save(&book, &untouched);
        assert_plain_formulas(&sheet_xml(&untouched));

        for (cell, formula, _) in WHOLE {
            book.set_input(SHEET, at(cell), &format!("={formula}"))
                .unwrap();
        }
        for (cell, _, input, _) in INTERSECTED {
            book.set_input(SHEET, at(cell), input).unwrap();
        }
        assert_shown(&book);
        let edited = dir.path().join("edited.xlsx");
        save(&book, &edited);
        assert_plain_formulas(&sheet_xml(&edited));
        for reopened_by in READERS {
            assert_shown(&open(&edited, reopened_by));
        }
    }
}

#[test]
fn an_edit_recalculates_the_whole_range_and_undo_gives_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    write_source(&path);
    for reader in READERS {
        let mut book = open(&path, reader);
        book.set_input(SHEET, at("A3"), "-30").unwrap();
        let shown = |book: &Workbook, cell| book.cell(SHEET, at(cell)).text;
        assert_eq!(shown(&book, "C1"), "33");
        assert_eq!(shown(&book, "C5"), "30");
        assert_eq!(shown(&book, "E2"), "2");
        book.undo().unwrap();
        assert_shown(&book);
        book.redo().unwrap();
        assert_eq!(shown(&book, "C1"), "33");
    }
}

#[test]
fn an_explicit_intersection_survives_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source);
    let saved = dir.path().join("saved.xlsx");
    let mut book = open(&source, XlsxReader::Fast);
    let input = "=SUMPRODUCT(ABS(@A1:A3))";
    book.set_input(SHEET, at("C2"), input).unwrap();
    save(&book, &saved);
    assert_eq!(
        formula_of(&sheet_xml(&saved), "C2"),
        "<f>SUMPRODUCT(ABS(_xlfn.SINGLE(A1:A3)))"
    );
    for reader in READERS {
        let reopened = open(&saved, reader);
        assert_eq!(reopened.input(SHEET, at("C2")), input);
        assert_eq!(reopened.cell(SHEET, at("C2")).text, "2");
    }
}

fn replace_in_sheet(path: &Path, replacements: &[(&str, &str)]) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == SHEET_PART {
            let mut xml = String::from_utf8(bytes).unwrap();
            for (from, to) in replacements {
                assert_eq!(xml.matches(from).count(), 1, "{from}");
                xml = xml.replace(from, to);
            }
            bytes = xml.into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn a_shared_formula_keeps_its_ranges_whole_in_every_cell() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, value) in (0..).zip([1.0, -2.0, 3.0, -4.0]) {
        sheet.write_number(row, 0, value).unwrap();
    }
    sheet.write_formula(0, 1, "=1+1").unwrap();
    sheet.write_formula(1, 1, "=2+2").unwrap();
    source.save(&path).unwrap();
    replace_in_sheet(
        &path,
        &[
            (
                "<f>1+1</f>",
                "<f t=\"shared\" ref=\"B1:B2\" si=\"0\">SUMPRODUCT(ABS(A1:A3))</f>",
            ),
            ("<f>2+2</f>", "<f t=\"shared\" si=\"0\"/>"),
        ],
    );
    for reader in READERS {
        let book = open(&path, reader);
        assert_eq!(book.cell(SHEET, at("B1")).text, "6");
        assert_eq!(book.cell(SHEET, at("B2")).text, "9");
        assert_eq!(book.input(SHEET, at("B2")), "=SUMPRODUCT(ABS(A2:A4))");
    }
}

#[test]
fn whole_columns_are_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("columns.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 1.0).unwrap();
    sheet.write_number(999, 0, -2.0).unwrap();
    sheet.write_formula(4, 2, "=SUMPRODUCT(ABS(A:A))").unwrap();
    source.save(&path).unwrap();
    let book = open(&path, XlsxReader::Fast);
    assert_eq!(book.cell(SHEET, at("C5")).text, "3");
}
