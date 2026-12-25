// A formula Excel saved as a plain one, over a name that was one cell when it was typed and is a
// range now (#730): what LET computes on takes the cell of its row, not the first one.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::Workbook as Source;
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

// The formula and what Excel 2021 shows in row 2 and in row 8, with 10, 20 and 30 in A1:A3 and
// `Start` pointing at them.
const MEASURED: [(&str, &str, &str); 27] = [
    ("LET(x,Start,x)", "20", "#VALUE!"),
    ("LET(x,Start,x*2)", "40", "#VALUE!"),
    ("LET(x,1,x+Start)", "21", "#VALUE!"),
    ("LET(x,Start,ABS(x))", "20", "#VALUE!"),
    ("LET(x,Start*2,x)", "40", "#VALUE!"),
    ("LET(x,Start*2,SUM(x))", "40", "#VALUE!"),
    ("LET(x,ABS(Start),SUM(x))", "20", "#VALUE!"),
    ("LET(x,Start,SUM(x))", "60", "60"),
    ("LET(x,Start,SUM(x*2))", "40", "#VALUE!"),
    ("LET(x,Start,SUMPRODUCT(x*2))", "120", "120"),
    ("LET(x,Start,IF(x>15,1,0))", "1", "#VALUE!"),
    ("LET(x,Start,LET(y,x,y*2))", "40", "#VALUE!"),
    ("LET(x,Start,y,x*2,y+1)", "41", "#VALUE!"),
    ("LET(x,Start,INDEX(x,2))", "20", "20"),
    ("LET(x,Start,ROWS(x))", "3", "3"),
    ("LET(x,Start,COUNTIFS($A$1:$A$3,x))", "1", "0"),
    ("LET(x,Start,IF(TRUE,x))", "20", "#VALUE!"),
    ("SUM(LET(x,Start,x))", "60", "60"),
    ("SUM(LET(x,Start,x*2))", "40", "#VALUE!"),
    ("LET(x,Start,-x)", "-20", "#VALUE!"),
    ("1+LET(x,Start,x)", "21", "#VALUE!"),
    ("LET(x,Start,\"a\"&x)", "a20", "#VALUE!"),
    ("LET(x,$A$1:$A$3,y,Start,SUM(x)+y)", "80", "#VALUE!"),
    ("LET(x,Start,SUM(ABS(x)))", "20", "#VALUE!"),
    ("LET(x,Start,MAX(x,Start))", "30", "30"),
    ("LET(x,Start,(x))", "20", "#VALUE!"),
    ("LET(x,Start,y,x,SUM(y))", "60", "60"),
];

fn at(row: u32, column: usize) -> CellPos {
    let letter = |index: usize| char::from(b'A' + u8::try_from(index).unwrap());
    let name = match column {
        0..26 => letter(column).to_string(),
        _ => format!("{}{}", letter(column / 26 - 1), letter(column % 26)),
    };
    CellPos::parse_a1(&format!("{name}{row}")).unwrap()
}

// LET and its variables go with a prefix in a file.
fn as_in_a_file(formula: &str) -> String {
    let mut written = String::from("=");
    let mut word = String::new();
    for letter in formula.chars().chain(std::iter::once(' ')) {
        if letter.is_ascii_alphabetic() {
            word.push(letter);
            continue;
        }
        match word.as_str() {
            "LET" => written.push_str("_xlfn."),
            "x" | "y" => written.push_str("_xlpm."),
            _ => {}
        }
        written.push_str(&word);
        written.push(letter);
        word.clear();
    }
    written.trim_end().to_string()
}

fn write_source(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet().set_name("Sheet1").unwrap();
    for (row, value) in [(0, 10), (1, 5), (2, 30)] {
        sheet.write_number(row, 0, value).unwrap();
    }
    for (column, (formula, _, _)) in (2..).zip(MEASURED) {
        for row in [1, 7] {
            sheet
                .write_formula(row, column, as_in_a_file(formula).as_str())
                .unwrap();
        }
    }
    book.define_name("Start", "=Sheet1!$A$1:$A$3").unwrap();
    book.save(path).unwrap();
}

fn assert_as_excel(book: &Workbook, context: &str) {
    for (column, (formula, second, eighth)) in (2..).zip(MEASURED) {
        for (row, expected) in [(2, second), (8, eighth)] {
            let shown = book.cell(SHEET, at(row, column)).text;
            assert_eq!(shown, expected, "{context}: {formula} in row {row}");
        }
    }
}

#[test]
fn a_plain_let_over_a_range_takes_the_cell_of_its_row() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("let.xlsx");
        write_source(&path);
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        // The edit makes every formula be evaluated.
        book.set_input(SHEET, at(2, 0), "20").unwrap();
        assert_as_excel(&book, "opened");

        let original = part(&path);
        assert!(!original.contains(r#"t="array""#), "{original}");
        for name in ["let.xlsx", "whole.xlsm"] {
            let saved = dir.path().join(name);
            save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
            assert_eq!(formulas(&part(&saved)), formulas(&original), "{name}");
            let mut reopened = open_xlsx(&saved).unwrap().workbook;
            assert_as_excel(&reopened, name);
            reopened.set_input(SHEET, at(2, 0), "5").unwrap();
            reopened.set_input(SHEET, at(2, 0), "20").unwrap();
            assert_as_excel(&reopened, name);
        }
    }
}

fn part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut entry = archive.by_name("xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut entry, &mut xml).unwrap();
    xml
}

// The text of each formula, with the attributes that would make it an array.
fn formulas(sheet: &str) -> Vec<String> {
    roxmltree::Document::parse(sheet)
        .unwrap()
        .descendants()
        .filter(|node| node.has_tag_name("f"))
        .map(|node| format!("{:?} {:?}", node.attribute("t"), node.text()))
        .collect()
}
