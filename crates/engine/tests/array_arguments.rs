// Spec: a function of one value takes a range or an array as Excel does, one element at a time,
// through typing, undo, saving and opening again, while a plain formula of a file still reads
// the one cell of a range that its row meets.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::PathBuf;

use rust_xlsxwriter::{Formula, Workbook as Source};
use tempfile::TempDir;
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

// Over A1:A4 holding box, 12, nothing and fox.
const TOTALS: &[(&str, &str, &str)] = &[
    ("H1", "=SUMPRODUCT(--ISNUMBER(SEARCH(\"x\",A1:A4)))", "2"),
    ("H2", "=SUMPRODUCT(--ISNUMBER(FIND(\"o\",A1:A4)))", "2"),
    ("H3", "=SUMPRODUCT(--ISBLANK(A1:A4))", "1"),
    ("H4", "=SUMPRODUCT(LEN(A1:A4))", "8"),
    ("H5", "=SUMPRODUCT(--NOT(ISTEXT(A1:A4)))", "2"),
    ("H6", "=SUMPRODUCT(--EXACT(A1:A4,\"fox\"))", "1"),
];

// Each spills down from its first cell.
const SPILLS: &[(&str, &str, [&str; 4])] = &[
    ("C", "=ISNUMBER(A1:A4)", ["FALSE", "TRUE", "FALSE", "FALSE"]),
    ("D", "=LEN(A1:A4)", ["3", "2", "0", "3"]),
    (
        "E",
        "=SUBSTITUTE(A1:A4,\"o\",\"0\")",
        ["b0x", "12", "", "f0x"],
    ),
    ("F", "=IFERROR(SEARCH(\"x\",A1:A4),0)", ["3", "0", "0", "3"]),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn text(book: &Workbook, cell: &str) -> String {
    book.cell(SHEET, at(cell)).text
}

fn typed() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, value) in [("A1", "box"), ("A2", "12"), ("A4", "fox")] {
        book.set_input(SHEET, at(cell), value).unwrap();
    }
    for (cell, formula, _) in TOTALS {
        book.set_input(SHEET, at(cell), formula).unwrap();
    }
    for (column, formula, _) in SPILLS {
        book.set_input(SHEET, at(&format!("{column}1")), formula)
            .unwrap();
    }
    book
}

fn check_totals(book: &Workbook, when: &str) {
    for (cell, formula, value) in TOTALS {
        assert_eq!(text(book, cell), *value, "{when}: {formula}");
    }
}

fn check_spills(book: &Workbook, when: &str) {
    for (column, formula, values) in SPILLS {
        assert_eq!(book.input(SHEET, at(&format!("{column}1"))), *formula);
        for (row, value) in (1..).zip(values) {
            let shown = text(book, &format!("{column}{row}"));
            assert_eq!(shown, *value, "{when}: {formula} row {row}");
        }
    }
}

#[test]
fn one_value_functions_follow_edits_undo_and_redo() {
    let mut book = typed();
    check_totals(&book, "typed");
    check_spills(&book, "typed");
    book.set_input(SHEET, at("A3"), "xx").unwrap();
    assert_eq!(text(&book, "H1"), "3");
    assert_eq!(text(&book, "H3"), "0");
    assert_eq!(text(&book, "D3"), "2");
    book.undo().unwrap();
    check_totals(&book, "undone");
    check_spills(&book, "undone");
    book.redo().unwrap();
    assert_eq!(text(&book, "H1"), "3");
    assert_eq!(text(&book, "F3"), "1");
}

#[test]
fn undoing_the_formula_takes_its_whole_spill_away() {
    let mut book = typed();
    book.set_input(SHEET, at("G1"), "=TRIM(A1:A4)").unwrap();
    assert_eq!(text(&book, "G4"), "fox");
    book.undo().unwrap();
    assert_eq!(text(&book, "G1"), "");
    assert_eq!(text(&book, "G4"), "");
    book.redo().unwrap();
    assert_eq!(text(&book, "G4"), "fox");
}

#[test]
fn spilled_functions_are_the_same_after_saving_and_opening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, typed().to_xlsx().unwrap()).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        check_totals(&book, "opened");
        check_spills(&book, "opened");
        book.set_input(SHEET, at("A3"), "xx").unwrap();
        assert_eq!(text(&book, "H1"), "3");
        assert_eq!(text(&book, "D3"), "2");
        assert_eq!(text(&book, "F3"), "1");
    }
}

fn plain_formulas() -> (TempDir, PathBuf) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3 {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    for (row, column, formula, result) in [
        (1, 2, "=ISNUMBER(A1:A3)", "1"),
        (1, 3, "=LEN(A1:A3*10)", "2"),
        (1, 4, "=N(A1:A3)", "1"),
    ] {
        let formula = Formula::new(formula).set_result(result);
        sheet.write_formula(row, column, formula).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    source.save(&path).unwrap();
    (dir, path)
}

#[test]
fn a_plain_formula_of_a_file_never_starts_to_spill() {
    let (_dir, path) = plain_formulas();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(SHEET, at("A2"), "100").unwrap();
        assert_eq!(text(&book, "C2"), "TRUE");
        assert_eq!(text(&book, "D2"), "4");
        book.set_input(SHEET, at("A2"), "x").unwrap();
        assert_eq!(text(&book, "C2"), "FALSE");
        // N reads the first cell of a range, not the one in its row.
        book.set_input(SHEET, at("A1"), "7").unwrap();
        assert_eq!(text(&book, "E2"), "7");
        for cell in ["C3", "D3", "E3"] {
            assert_eq!(text(&book, cell), "", "{cell}");
        }
    }
}

fn sheet_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

// The `@` that opening a plain formula adds is not saved, or Excel would show it.
#[test]
fn a_plain_formula_over_an_array_is_saved_as_it_was() {
    let formulas = [
        "N(A1:A3*1)",
        "T(A1:A3&1)",
        "ABS(N(A1:A3*1))",
        "SUM(N(A1:A3*1))",
        "ABS(A1:A3*2)",
    ];
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3 {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    for (column, formula) in (2..).zip(formulas) {
        let formula = Formula::new(format!("={formula}")).set_result("0");
        sheet.write_formula(1, column, formula).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arrays.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        let saved = book.to_xlsx().unwrap();
        let xml = sheet_xml(&saved);
        for formula in formulas {
            let formula = formula.replace('&', "&amp;");
            assert!(xml.contains(&format!("<f>{formula}</f>")), "{formula}");
        }
        assert!(!xml.contains("SINGLE"));

        let copy = dir.path().join("saved.xlsx");
        std::fs::write(&copy, &saved).unwrap();
        let mut reopened = open_xlsx_with(&copy, reader).unwrap().workbook;
        for column in ["C", "D", "E", "F", "G"] {
            let cell = at(&format!("{column}2"));
            assert_eq!(reopened.input(SHEET, cell), book.input(SHEET, cell));
        }
        reopened.set_input(SHEET, at("A2"), "5").unwrap();
        for (cell, value) in [("C2", "5"), ("D2", "51"), ("E2", "5"), ("G2", "10")] {
            assert_eq!(text(&reopened, cell), value, "{cell}");
        }
    }
}

#[test]
fn a_plain_formula_of_a_file_shows_the_first_element_of_an_array() {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "abc").unwrap();
    for (column, formula) in [
        (1, "=ISNUMBER(SEARCH({\"a\",\"x\"},A1))"),
        (2, "=IF(ISNUMBER(SEARCH({\"x\",\"a\"},A1)),1,0)"),
        (3, "=LEN({\"four\";\"one\"})"),
        (4, "=C1+D1"),
    ] {
        let formula = Formula::new(formula).set_result("9");
        sheet.write_formula(0, column, formula).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("constants.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(SHEET, at("A1"), "xyz").unwrap();
        for (cell, value) in [("B1", "FALSE"), ("C1", "1"), ("E1", "5"), ("C2", "")] {
            assert_eq!(text(&book, cell), value, "{cell}");
        }
        book.set_input(SHEET, at("A1"), "abc").unwrap();
        for (cell, value) in [("B1", "TRUE"), ("C1", "0"), ("D1", "4"), ("E1", "4")] {
            assert_eq!(text(&book, cell), value, "{cell}");
        }
    }
}

// Over A1:A4 holding the keys 1, 2, 2 and 4, and B1:B4 the amounts 10, 20, 30 and 40.
const PER_CRITERION: &[(&str, &str, [&str; 2])] = &[
    ("D", "=COUNTIF(A1:A4,A1:A2)", ["1", "2"]),
    ("E", "=COUNTIFS(A1:A4,A1:A2,B1:B4,\">10\")", ["0", "2"]),
    ("F", "=SUMIFS(B1:B4,A1:A4,A1:A2)", ["10", "50"]),
    ("G", "=AVERAGEIF(A1:A4,A1:A2,B1:B4)", ["10", "25"]),
    ("H", "=AVERAGEIFS(B1:B4,A1:A4,A1:A2)", ["10", "25"]),
    ("I", "=MAXIFS(B1:B4,A1:A4,A1:A2)", ["10", "30"]),
    ("J", "=MINIFS(B1:B4,A1:A4,A1:A2)", ["10", "20"]),
    ("K", "=SUMIFS(B1:B4,A1:A4,{1;2})", ["10", "50"]),
];

fn check_criteria(book: &Workbook, when: &str) {
    for (column, formula, values) in PER_CRITERION {
        assert_eq!(book.input(SHEET, at(&format!("{column}1"))), *formula);
        for (row, value) in (1..).zip(values) {
            let shown = text(book, &format!("{column}{row}"));
            assert_eq!(shown, *value, "{when}: {formula} row {row}");
        }
    }
}

#[test]
fn criteria_functions_answer_per_criterion_through_undo_and_opening() {
    let mut book = Workbook::new_empty().unwrap();
    for (row, (key, amount)) in (1..).zip([("1", "10"), ("2", "20"), ("2", "30"), ("4", "40")]) {
        book.set_input(SHEET, at(&format!("A{row}")), key).unwrap();
        book.set_input(SHEET, at(&format!("B{row}")), amount)
            .unwrap();
    }
    for (column, formula, _) in PER_CRITERION {
        book.set_input(SHEET, at(&format!("{column}1")), formula)
            .unwrap();
    }
    check_criteria(&book, "typed");
    book.set_input(SHEET, at("A4"), "2").unwrap();
    assert_eq!(text(&book, "D2"), "3");
    assert_eq!(text(&book, "F2"), "90");
    book.undo().unwrap();
    check_criteria(&book, "undone");
    book.redo().unwrap();
    assert_eq!(text(&book, "I2"), "40");
    book.undo().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("criteria.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    for reader in READERS {
        let mut opened = open_xlsx_with(&path, reader).unwrap().workbook;
        check_criteria(&opened, "opened");
        opened.set_input(SHEET, at("A4"), "2").unwrap();
        assert_eq!(text(&opened, "K2"), "90");
    }
}

// Column D holds the key of its own row: a plain formula of a file reads only that one.
#[test]
fn a_plain_formula_of_a_file_reads_the_criterion_of_its_row() {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, key) in [(0, 1.0), (1, 2.0), (2, 2.0)] {
        sheet.write_number(row, 0, key).unwrap();
        sheet.write_number(row, 1, key * 10.0).unwrap();
        sheet.write_number(row, 3, key).unwrap();
    }
    for (column, formula) in [
        (5, "=COUNTIF(A1:A3,D1:D3)"),
        (6, "=SUMIFS(B1:B3,A1:A3,D1:D3)"),
        (7, "=SUMIF(A1:A3,D1:D3,B1:B3)"),
    ] {
        let formula = Formula::new(formula).set_result("0");
        sheet.write_formula(1, column, formula).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(SHEET, at("A1"), "2").unwrap();
        assert_eq!(text(&book, "F2"), "3");
        assert_eq!(text(&book, "G2"), "50");
        assert_eq!(text(&book, "H2"), "50");
        assert_eq!(text(&book, "F3"), "");
    }
}

// Over A1:A4 holding the keys 1, 2, 2 and 4, and B1:B4 the amounts 10, 20, 30 and 40.
const PER_VALUE: &[(&str, &str, [&str; 2])] = &[
    ("D", "=MATCH(A3:A4,A1:A4,0)", ["2", "4"]),
    ("E", "=VLOOKUP(A3:A4,A1:B4,2,FALSE)", ["20", "40"]),
    ("F", "=XLOOKUP(A3:A4,A1:A4,B1:B4)", ["20", "40"]),
    ("G", "=XMATCH(A3:A4,A1:A4)", ["2", "4"]),
    ("H", "=LOOKUP(A3:A4,A1:A4,B1:B4)", ["30", "40"]),
    ("I", "=LARGE(B1:B4,A1:A2)", ["40", "30"]),
    ("J", "=SWITCH(A3:A4,2,\"two\",\"other\")", ["two", "other"]),
    ("K", "=IFS(A3:A4>2,B3:B4,TRUE,0)", ["0", "40"]),
];
const OVER_ARRAYS: &[(&str, &str, &str)] = &[
    ("L1", "=PRODUCT(A1:A4*1)", "16"),
    ("L2", "=CONCAT(A1:A4&\"-\")", "1-2-2-4-"),
    ("L3", "=TEXTJOIN(\",\",TRUE,A1:A4*1)", "1,2,2,4"),
    ("L4", "=NPV(1,B1:B4*1)", "$16.25"),
    ("L5", "=AVERAGE({1,TRUE,3})", "2"),
];

fn check_values(book: &Workbook, when: &str) {
    for (column, formula, values) in PER_VALUE {
        assert_eq!(book.input(SHEET, at(&format!("{column}1"))), *formula);
        for (row, value) in (1..).zip(values) {
            let shown = text(book, &format!("{column}{row}"));
            assert_eq!(shown, *value, "{when}: {formula} row {row}");
        }
    }
    for (cell, formula, value) in OVER_ARRAYS {
        assert_eq!(text(book, cell), *value, "{when}: {formula}");
    }
}

#[test]
fn lookups_and_choices_answer_per_value_through_undo_and_opening() {
    let mut book = Workbook::new_empty().unwrap();
    for (row, (key, amount)) in (1..).zip([("1", "10"), ("2", "20"), ("2", "30"), ("4", "40")]) {
        book.set_input(SHEET, at(&format!("A{row}")), key).unwrap();
        book.set_input(SHEET, at(&format!("B{row}")), amount)
            .unwrap();
    }
    for (column, formula, _) in PER_VALUE {
        book.set_input(SHEET, at(&format!("{column}1")), formula)
            .unwrap();
    }
    for (cell, formula, _) in OVER_ARRAYS {
        book.set_input(SHEET, at(cell), formula).unwrap();
    }
    check_values(&book, "typed");
    book.set_input(SHEET, at("A4"), "1").unwrap();
    assert_eq!(text(&book, "D2"), "1");
    assert_eq!(text(&book, "F2"), "10");
    book.undo().unwrap();
    check_values(&book, "undone");
    book.redo().unwrap();
    assert_eq!(text(&book, "K2"), "0");
    book.undo().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lookups.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    for reader in READERS {
        let mut opened = open_xlsx_with(&path, reader).unwrap().workbook;
        check_values(&opened, "opened");
        opened.set_input(SHEET, at("B4"), "50").unwrap();
        assert_eq!(text(&opened, "E2"), "50");
        assert_eq!(text(&opened, "I1"), "50");
    }
}

#[test]
fn a_plain_formula_of_a_file_looks_for_the_value_of_its_row() {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3 {
        let key = f64::from(row + 1);
        sheet.write_number(row, 0, key).unwrap();
        sheet.write_number(row, 1, key * 10.0).unwrap();
    }
    for (column, formula) in [
        (3, "=MATCH(A1:A3,A1:A3,0)"),
        (4, "=VLOOKUP(A1:A3,A1:B3,2,FALSE)"),
        (5, "=LARGE(B1:B3,A1:A3)"),
    ] {
        let formula = Formula::new(formula).set_result("0");
        sheet.write_formula(1, column, formula).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_input(SHEET, at("A2"), "3").unwrap();
        assert_eq!(text(&book, "D2"), "2");
        assert_eq!(text(&book, "E2"), "20");
        assert_eq!(text(&book, "F2"), "10");
        assert_eq!(text(&book, "D3"), "");
    }
}

// Over A1:A4 holding 1, 2, 4 and 8: typed, plain in a file, where only SUMPRODUCT reads every
// position, and saved from either.
const NUMBERED: &[(&str, &str, &str)] = &[
    ("SUM(LARGE(A1:A4,ROW(1:3)))", "14", "8"),
    ("AVERAGE(SMALL(A1:A4,ROW(A1:A2)))", "1.5", "1"),
    ("SUM(LARGE(A1:A4,ROW(INDIRECT(\"1:3\"))))", "14", "8"),
    ("SUMPRODUCT(LARGE(A1:A4,ROW(1:3)))", "14", "14"),
    (
        "SUMPRODUCT(LARGE(A1:A4,ROW(INDIRECT(\"1:3\"))))",
        "14",
        "14",
    ),
    ("SUMPRODUCT(SMALL(A1:A4,COLUMN(A1:C1)))", "7", "7"),
    ("SUMPRODUCT((A1:A4>1)*ROW(A1:A4))", "9", "9"),
    ("SUM(ROW(A2:A4))", "9", "2"),
    ("SUM(COLUMN(B1:D1))", "9", "2"),
    ("SUM(ROW(A1:A3))", "6", "1"),
    ("SUMPRODUCT(MAX(ROW(A1:A3)))", "3", "3"),
    ("SUMPRODUCT(MAX((A1:A4>1)*ROW(A1:A4)))", "4", "4"),
    ("SUM(CHOOSE(1,ROW(A5:A7)))", "18", "5"),
    ("SUMPRODUCT(CHOOSE(1,ROW(A5:A7)))", "18", "5"),
    ("SUMPRODUCT(CHOOSE(ROW(1:2),10,20))", "30", "10"),
    ("INDEX(ROW(1:3),2)", "2", "2"),
];

fn check_numbered(book: &Workbook, plain: bool, when: &str) {
    for (row, (formula, typed_value, plain_value)) in (1..).zip(NUMBERED) {
        let value = if plain { plain_value } else { typed_value };
        assert_eq!(text(book, &format!("H{row}")), *value, "{when}: {formula}");
    }
}

fn check_numbered_after_saving(book: &Workbook, plain: bool, when: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    for reader in READERS {
        let mut opened = open_xlsx_with(&path, reader).unwrap().workbook;
        opened.set_input(SHEET, at("A4"), "9").unwrap();
        opened.set_input(SHEET, at("A4"), "8").unwrap();
        check_numbered(&opened, plain, when);
    }
}

#[test]
fn row_and_column_number_every_position_typed_plain_and_reopened() {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, value) in [("A1", "1"), ("A2", "2"), ("A3", "4"), ("A4", "8")] {
        book.set_input(SHEET, at(cell), value).unwrap();
    }
    for (row, (formula, ..)) in (1..).zip(NUMBERED) {
        book.set_input(SHEET, at(&format!("H{row}")), &format!("={formula}"))
            .unwrap();
    }
    check_numbered(&book, false, "typed");
    check_numbered_after_saving(&book, false, "typed and saved");

    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, value) in [(0, 1.0), (1, 2.0), (2, 4.0), (3, 0.0)] {
        sheet.write_number(row, 0, value).unwrap();
    }
    for (row, (formula, ..)) in (0..).zip(NUMBERED) {
        let formula = Formula::new(format!("={formula}")).set_result("0");
        sheet.write_formula(row, 7, formula).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    source.save(&path).unwrap();
    for reader in READERS {
        let mut opened = open_xlsx_with(&path, reader).unwrap().workbook;
        opened.set_input(SHEET, at("A4"), "8").unwrap();
        check_numbered(&opened, true, "plain");
        check_numbered_after_saving(&opened, true, "plain and saved");
    }
}
