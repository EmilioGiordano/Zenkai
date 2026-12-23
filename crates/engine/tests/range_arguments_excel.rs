// Spec: `:` takes the reference INDEX returns, a sign applies to every cell of a range, and
// ROWS and COLUMNS measure a reference without reading it. The values under EXCEL_VALUES were
// computed by Excel 16.0 build 14334.
#![allow(clippy::unwrap_used)]

use ironcalc::base::UserModel;
use zenkai_engine::{Engine, Workbook, open_xlsx};
use zenkai_types::{CellPos, SheetId};

const EXCEL_VALUES: &[(&str, &str)] = &[
    ("=ROWS(-C1:C4)", "4"),
    ("=ROWS(C1:INDEX(C:C,4))", "4"),
    ("=ROWS(INDEX(A1:B2,1,1))", "1"),
];

const NAME_VALUES: &[(&str, &str)] = &[("=ROWS(t)", "1")];

const FROM_THE_RULE: &[(&str, &str)] = &[
    ("=COLUMNS(-C1:C4)", "1"),
    ("=COLUMNS(C1:INDEX(C:C,4))", "1"),
    ("=COLUMNS(INDEX(A1:B2,1,1))", "1"),
    ("=SUM(C1:INDEX(C:C,4))", "10"),
    ("=SUM(INDEX(C:C,2):C4)", "9"),
    ("=SUM(INDEX(C:C,2):INDEX(C:C,3))", "5"),
    ("=SUM(C4:INDEX(C:C,1))", "10"),
    ("=SUM(-C1:C4)", "-10"),
    ("=SUM(C1:C4%)", "0.1"),
    ("=-C2", "-2"),
    ("=C2%", "0.02"),
    ("=SUM(C1:OFFSET(C1,3,0))", "10"),
];

const NAME_FROM_THE_RULE: &[(&str, &str)] = &[("=COLUMNS(t)", "1"), ("=ROWS(C1:t)", "4")];

fn cells() -> Vec<(i32, i32, String)> {
    let mut cells = vec![(1, 1, "=1/0".to_string())];
    cells.extend((1..=4).map(|row| (row, 3, row.to_string())));
    cells
}

fn mismatches<'a>(
    expected: impl Iterator<Item = &'a (&'a str, &'a str)>,
    shown: impl Fn(i32) -> String,
) -> Vec<String> {
    (1..)
        .zip(expected)
        .filter_map(|(row, (formula, expected))| {
            let shown = shown(row);
            (shown != *expected).then(|| format!("{formula}: {shown}, expected {expected}"))
        })
        .collect()
}

#[test]
fn a_name_is_measured_without_reading_its_cell() {
    let mut model = UserModel::new_empty("names", "en", "UTC", "en").unwrap();
    for (row, column, text) in cells() {
        model.set_user_input(0, row, column, &text).unwrap();
    }
    model.set_user_input(0, 4, 3, "=1/0").unwrap();
    model.new_defined_name("t", None, "Sheet1!$C$4").unwrap();
    let expected = || NAME_VALUES.iter().chain(NAME_FROM_THE_RULE);
    for (row, (formula, _)) in (1..).zip(expected()) {
        model.set_user_input(0, row, 8, formula).unwrap();
    }
    let wrong = mismatches(expected(), |row| {
        model.get_formatted_cell_value(0, row, 8).unwrap()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// Excel reads a formula with no array mark as one that gives a single value.
#[test]
fn a_plain_minus_over_a_range_from_a_file_does_not_spill() {
    let mut source = rust_xlsxwriter::Workbook::new();
    let rows = source.add_worksheet();
    for row in 0..3 {
        rows.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    rows.write_formula(1, 4, rust_xlsxwriter::Formula::new("=-A1:A3"))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source.save(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
    book.set_input(sheet, at("A2"), "20").unwrap();
    assert_eq!(book.cell(sheet, at("E2")).text, "-20");
    assert_eq!(book.cell(sheet, at("E1")).text, "");
    assert_eq!(book.cell(sheet, at("E3")).text, "");
}

#[test]
fn range_arguments_give_the_same_after_undo_redo_and_reopening() {
    let at = |row: i32, column: &str| CellPos::parse_a1(&format!("{column}{row}")).unwrap();
    let sheet = SheetId(0);
    let mut book = Workbook::new_empty().unwrap();
    for (row, column, text) in cells() {
        let column = if column == 1 { "A" } else { "C" };
        book.set_input(sheet, at(row, column), &text).unwrap();
    }
    let expected = || EXCEL_VALUES.iter().chain(FROM_THE_RULE);
    for (row, (formula, _)) in (1..).zip(expected()) {
        book.set_input(sheet, at(row, "H"), formula).unwrap();
    }
    let check = |book: &Workbook, when: &str| {
        let wrong = mismatches(expected(), |row| book.cell(sheet, at(row, "H")).text);
        assert!(wrong.is_empty(), "{when}\n{}", wrong.join("\n"));
    };
    check(&book, "typed");

    book.set_input(sheet, at(2, "C"), "20").unwrap();
    assert_eq!(book.cell(sheet, at(7, "H")).text, "28");
    book.undo().unwrap();
    check(&book, "undone");
    book.redo().unwrap();
    assert_eq!(book.cell(sheet, at(7, "H")).text, "28");
    book.undo().unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    let reopened = open_xlsx(&path).unwrap().workbook;
    check(&reopened, "reopened");
    for (row, (formula, _)) in (1..).zip(expected()) {
        assert_eq!(reopened.input(sheet, at(row, "H")), *formula);
    }
}
