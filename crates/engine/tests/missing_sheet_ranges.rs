// Spec: a formula that reads a sheet that is not there, such as a deleted one, keeps that name
// when another sheet is renamed or copied. It never starts to read the other sheet.
#![allow(clippy::unwrap_used)]

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const READER: SheetId = SheetId(0);
const COSTS: SheetId = SheetId(1);
const SALES: SheetId = SheetId(2);

const FORMULAS: [&str; 3] = [
    "=SUM(Sales!A1:A2)",
    "=SUM(Sales!A:A)+Sales!A1",
    "=SUM(Costs!A1:A2)",
];

fn opened(path: &std::path::Path) -> Workbook {
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    for (row, (formula, value)) in (0..).zip(FORMULAS.iter().zip(["3", "4", "300"])) {
        reader
            .write_formula(row, 0, Formula::new(*formula).set_result(value))
            .unwrap();
    }
    for (name, scale) in [("Costs", 100), ("Sales", 1)] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        sheet.write_number(0, 0, scale).unwrap();
        sheet.write_number(1, 0, 2 * scale).unwrap();
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn at(row: usize) -> CellPos {
    CellPos::parse_a1(&format!("A{row}")).unwrap()
}

fn read(book: &Workbook) -> Vec<(String, String)> {
    (1..=FORMULAS.len())
        .map(|row| {
            let text = book.cell(READER, at(row)).text;
            (book.input(READER, at(row)), text)
        })
        .collect()
}

#[test]
fn renaming_a_sheet_leaves_the_ranges_of_a_deleted_one_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    let start = read(&book);
    assert_eq!(start[0].1, "3");
    book.delete_sheet(SALES).unwrap();
    let lost = read(&book);
    book.rename_sheet(COSTS, "Expenses").unwrap();
    let renamed = read(&book);
    assert_eq!(renamed[..2], lost[..2]);
    assert_eq!(renamed[2].0, "=SUM(Expenses!A1:A2)");
    assert_eq!(renamed[2].1, "300");
    let copy = dir.path().join("copy.xlsx");
    save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
    assert_eq!(read(&open_xlsx(&copy).unwrap().workbook), renamed);
    book.undo().unwrap();
    assert_eq!(read(&book), lost);
    book.undo().unwrap();
    assert_eq!(read(&book), start);
}

#[test]
fn copying_a_sheet_leaves_its_ranges_of_a_deleted_one_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    book.delete_sheet(SALES).unwrap();
    let lost = read(&book);
    let sheets = book.sheets();
    book.duplicate_sheet(READER).unwrap();
    let copy = book
        .sheets()
        .into_iter()
        .find(|sheet| sheets.iter().all(|old| old.name != sheet.name))
        .unwrap();
    for (row, (formula, value)) in (1..).zip(&lost) {
        assert_eq!(book.input(copy.id, at(row)), *formula);
        assert_eq!(book.cell(copy.id, at(row)).text, *value);
    }
}
