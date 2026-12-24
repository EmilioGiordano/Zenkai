// A column filled as one area whose formula reads a name: every value follows the name, through
// undo, redo, a save and a new open.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use ironcalc::base::UserModel;
use ironcalc::base::types::Cell;
use rust_xlsxwriter::Workbook as Source;
use zenkai_types::{CellPos, Range, SheetId};

use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

const SHEET: SheetId = SheetId(0);
// More than the 256 cells the engine keeps as one area from.
const ROWS: i32 = 400;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1:A400 hold 1 to 400.
fn opened(path: &Path) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, value) in (0u32..).zip(1..=ROWS) {
        sheet.write_number(row, 0, f64::from(value)).unwrap();
    }
    source.define_name("Rate", "=0.21").unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

#[track_caller]
fn assert_one_formula(book: &Workbook) {
    let sheet = &book.model.get_model().workbook.worksheets[0];
    let formulas: Vec<Option<i32>> = (1..=ROWS)
        .map(|row| match sheet.cell(row, 2) {
            Some(Cell::CellFormula { f, .. }) => Some(*f),
            _ => None,
        })
        .collect();
    assert!(formulas[0].is_some());
    assert!(formulas.iter().all(|formula| *formula == formulas[0]));
}

#[track_caller]
fn assert_rate(book: &Workbook, rate: f64) {
    let mut whole = UserModel::from_bytes(&book.model.to_bytes(), "en").unwrap();
    whole.evaluate();
    let sheets =
        [book.model.get_model(), whole.get_model()].map(|model| &model.workbook.worksheets[0]);
    for row in 1..=ROWS {
        let expected = f64::from(row) * rate + 1.0;
        let number = book.cell(SHEET, pos(&format!("B{row}"))).number.unwrap();
        assert!(
            (number - expected).abs() <= expected * 1e-12,
            "B{row} is {number}, not {expected}"
        );
        let [kept, evaluated] = sheets.map(|sheet| sheet.cell(row, 2));
        assert_eq!(kept, evaluated, "B{row}");
    }
    assert_eq!(sheets[0].sheet_data, sheets[1].sheet_data);
}

fn set_rate(book: &mut Workbook, formula: &str) {
    book.model
        .update_defined_name("Rate", None, "Rate", None, formula)
        .unwrap();
}

#[test]
fn a_filled_column_follows_the_name_its_formula_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("filled.xlsx");
    let mut book = opened(&path);
    book.set_input(SHEET, pos("B1"), "=A1*Rate+1").unwrap();
    let column = Range::new(pos("B1"), pos(&format!("B{ROWS}")));
    book.fill(SHEET, column, true).unwrap();
    assert_one_formula(&book);
    assert_rate(&book, 0.21);

    set_rate(&mut book, "=0.5");
    assert_rate(&book, 0.5);
    book.undo().unwrap();
    assert_rate(&book, 0.21);
    book.redo().unwrap();
    assert_rate(&book, 0.5);

    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    assert_one_formula(&book);
    assert_rate(&book, 0.5);
    set_rate(&mut book, "=2");
    assert_rate(&book, 2.0);
    book.undo().unwrap();
    assert_rate(&book, 0.5);
}
