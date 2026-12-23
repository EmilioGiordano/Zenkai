// Spec: `--` turns booleans and text into numbers, as in Excel, and every minus of a formula is
// kept when it is shown, saved, moved and opened again.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use ironcalc::base::UserModel;
use ironcalc::base::cf_types::{CfRule, CfRuleInput};
use ironcalc::base::types::Dxf;
use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx, open_xlsx_with};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);

// Over A1:A3 holding 1, 2 and 3.
const VALUES: &[(&str, &str)] = &[
    ("=SUMPRODUCT(--(A1:A3>0))", "3"),
    ("=SUMPRODUCT(--(A1:A3>1),A1:A3)", "5"),
    ("=SUM(--(A1:A3>1))", "2"),
    ("=MATCH(1,--(A1:A3>1),0)", "2"),
    ("=SUM(FILTER(A1:A3,--(A1:A3>1)))", "5"),
    ("=COUNT(--(A1:A3>1))", "3"),
    ("=--TRUE", "1"),
    ("=--\"5\"", "5"),
    ("=ISNUMBER(--\"5\")", "TRUE"),
    ("=--A2", "2"),
    ("=-(-A2)", "2"),
    ("=---1", "-1"),
    ("=2--1", "3"),
    ("=-2^2", "4"),
    ("=2^-1", "0.5"),
    ("=--A2%", "0.02"),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn numbers() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("A1", "1"), ("A2", "2"), ("A3", "3")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn text(book: &Workbook, cell: &str) -> String {
    book.cell(SHEET, at(cell)).text
}

fn check(book: &Workbook, when: &str) {
    for (row, (formula, value)) in (1..).zip(VALUES) {
        let cell = format!("H{row}");
        assert_eq!(text(book, &cell), *value, "{when}: {formula}");
        assert_eq!(book.input(SHEET, at(&cell)), *formula, "{when}");
    }
}

fn sheet_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn double_minus_counts_and_is_kept_through_undo_and_reopening() {
    let mut book = numbers();
    for (row, (formula, _)) in (1..).zip(VALUES) {
        book.set_input(SHEET, at(&format!("H{row}")), formula)
            .unwrap();
    }
    check(&book, "typed");
    book.set_input(SHEET, at("A1"), "-1").unwrap();
    assert_eq!(text(&book, "H1"), "2");
    book.undo().unwrap();
    check(&book, "undone");
    book.redo().unwrap();
    assert_eq!(text(&book, "H1"), "2");
    book.undo().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        check(&reopened, "reopened");
        reopened.set_input(SHEET, at("A1"), "-1").unwrap();
        assert_eq!(text(&reopened, "H1"), "2");
    }
}

#[test]
fn a_file_with_double_minus_keeps_it_when_saved() {
    let mut source = Source::new();
    let rows = source.add_worksheet();
    for row in 0..3 {
        rows.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    let counted = Formula::new("=SUMPRODUCT(--(A1:A3>0))").set_result("3");
    rows.write_formula(0, 2, counted).unwrap();
    let summed = Formula::new("=SUM(--(A1:A3>1))").set_result("2");
    rows.write_array_formula(1, 2, 1, 2, summed).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source.save(&path).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(text(&book, "C1"), "3");
        book.set_input(SHEET, at("A1"), "-1").unwrap();
        assert_eq!(text(&book, "C1"), "2");
        assert_eq!(text(&book, "C2"), "2");
        let saved = dir.path().join("saved.xlsx");
        std::fs::write(&saved, book.to_xlsx().unwrap()).unwrap();
        let xml = sheet_part(&saved);
        assert!(xml.contains("SUMPRODUCT(--(A1:A3&gt;0))"), "{xml}");
        assert!(xml.contains("SUM(--(A1:A3&gt;1))"), "{xml}");
    }
}

#[test]
fn a_column_of_shared_formulas_keeps_its_double_minus() {
    let mut book = numbers();
    let filled = Range::parse_a1("B1:B3").unwrap();
    book.fill_with(SHEET, at("B1"), "=--(A1>1)", filled)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    let mut reopened = open_xlsx(&path).unwrap().workbook;
    reopened.set_input(SHEET, at("A1"), "9").unwrap();
    for row in 1..=3 {
        let cell = format!("B{row}");
        assert_eq!(reopened.input(SHEET, at(&cell)), format!("=--(A{row}>1)"));
        assert_eq!(text(&reopened, &cell), "1");
    }
}

#[test]
fn a_moved_formula_and_a_rule_keep_their_double_minus() {
    let mut model = UserModel::new_empty("rules", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 5, 2, "=--(A5>1)").unwrap();
    let rule = CfRuleInput::Formula {
        formula: "=--($A2>3)".to_string(),
        format: Dxf::default(),
        stop_if_true: false,
    };
    model.add_conditional_formatting(0, "A2:A6", rule).unwrap();
    model.insert_rows(0, 1, 1).unwrap();
    assert_eq!(model.get_cell_content(0, 6, 2).unwrap(), "=--(A6>1)");
    let rules = &model.get_model().workbook.worksheets[0].conditional_formatting;
    let CfRule::Formula { formula, .. } = &rules[0].cf_rule else {
        panic!("{:?}", rules[0].cf_rule);
    };
    assert_eq!(formula.trim_start_matches('='), "--($A3>3)");
}

#[test]
fn a_text_gives_the_same_number_alone_and_inside_an_array() {
    let mut book = Workbook::new_empty().unwrap();
    for (typed, number) in [
        ("TRUE", "1"),
        ("'5", "5"),
        ("' 5 ", "5"),
        ("=\"\"", "#VALUE!"),
        ("", "0"),
        ("'1/2/2024", "45293"),
        ("'1,000", "1000"),
        ("'5%", "0.05"),
        ("'abc", "#VALUE!"),
        ("'inf", "#VALUE!"),
        ("'nan", "#VALUE!"),
        ("'1e999", "#VALUE!"),
        ("=1/0", "#DIV/0!"),
        ("=NA()", "#N/A"),
    ] {
        book.set_input(SHEET, at("A1"), typed).unwrap();
        book.set_input(SHEET, at("C1"), "=--A1").unwrap();
        book.set_input(SHEET, at("C2"), "=SUM(--(A1:A2))").unwrap();
        assert_eq!(text(&book, "C1"), number, "{typed} alone");
        assert_eq!(text(&book, "C2"), number, "{typed} in an array");
    }
}
