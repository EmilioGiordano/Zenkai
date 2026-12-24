// What an edit evaluates in a file whose formulas use a name, each stored on its own with a
// value, as Excel writes them.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_types::{CellPos, RowIdx, SheetId};

use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

const SHEET: SheetId = SheetId(0);
const ROWS: u32 = 4_000;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1:A4000 hold 1 to 4000, and `formula` gives the one of column B in each row.
fn opened(path: &Path, formula: impl Fn(u32) -> String) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..ROWS {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
        let formula = Formula::new(formula(row + 1)).set_result("7");
        sheet.write_formula(row, 1, formula).unwrap();
    }
    source.define_name("Rate", "=0.21").unwrap();
    source
        .define_name("Tot", &format!("=SUM(Sheet1!$A$1:$A${ROWS})"))
        .unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

#[track_caller]
fn assert_number(book: &Workbook, a1: &str, expected: f64) {
    let number = book.cell(SHEET, pos(a1)).number.unwrap();
    assert!(
        (number - expected).abs() <= expected * 1e-12,
        "{a1} is {number}, not {expected}"
    );
}

// The formulas `edit` evaluates, which must not be all of them by falling back.
#[track_caller]
fn evaluated_by(book: &mut Workbook, edit: impl FnOnce(&mut Workbook)) -> u64 {
    let counts = |book: &Workbook| {
        let model = book.model.get_model();
        (model.full_evaluations(), model.formulas_reevaluated())
    };
    let (full, some) = counts(book);
    edit(book);
    let (full_after, some_after) = counts(book);
    assert_eq!(full_after, full);
    some_after - some
}

fn write(cell: &str, text: &str) -> impl FnOnce(&mut Workbook) {
    move |book| book.set_input(SHEET, pos(cell), text).unwrap()
}

fn saved_and_opened(book: &Workbook, path: &Path) -> Workbook {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    open_xlsx(path).unwrap().workbook
}

#[test]
fn an_edit_of_a_file_evaluates_only_the_cells_with_a_constant_name_it_reaches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("constant.xlsx");
    let mut book = opened(&path, |row| format!("=A{row}*Rate+1"));
    for _ in 0..2 {
        assert_number(&book, "B5", 5.0 * 0.21 + 1.0);
        assert_eq!(evaluated_by(&mut book, write("D1", "7")), 0);
        assert_eq!(evaluated_by(&mut book, write("A5", "100")), 1);
        assert_number(&book, "B5", 100.0 * 0.21 + 1.0);
        assert_eq!(evaluated_by(&mut book, |book| book.undo().unwrap()), 1);
        assert_number(&book, "B5", 5.0 * 0.21 + 1.0);

        // As the agent writes.
        let rows = [vec!["8".to_string()], vec!["9".to_string()]];
        let block = |book: &mut Workbook| book.set_inputs(SHEET, pos("D1"), &rows).unwrap();
        assert_eq!(evaluated_by(&mut book, block), 0);

        let insert = |book: &mut Workbook| {
            book.insert_rows(SHEET, RowIdx::new(9).unwrap(), 1).unwrap();
        };
        assert_eq!(evaluated_by(&mut book, insert), 0);
        assert_number(&book, "B11", 10.0 * 0.21 + 1.0);
        assert_eq!(evaluated_by(&mut book, write("A11", "100")), 1);
        assert_number(&book, "B11", 100.0 * 0.21 + 1.0);
        assert_eq!(evaluated_by(&mut book, |book| book.undo().unwrap()), 1);
        assert_eq!(evaluated_by(&mut book, |book| book.undo().unwrap()), 0);

        assert_eq!(evaluated_by(&mut book, write("D9", "7")), 0);
        book = saved_and_opened(&book, &path);
    }
}

// Every cell shows a share of the total, so all of them follow an edit of what it adds.
#[test]
fn an_edit_of_a_file_evaluates_the_cells_with_a_total_only_when_the_total_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("total.xlsx");
    let mut book = opened(&path, |row| format!("=A{row}/Tot"));
    let total = f64::from(ROWS * (ROWS + 1) / 2);
    for _ in 0..2 {
        assert_number(&book, "B5", 5.0 / total);
        assert_eq!(evaluated_by(&mut book, write("D1", "7")), 0);
        let all = u64::from(ROWS);
        assert_eq!(evaluated_by(&mut book, write("A5", "100")), all);
        assert_number(&book, "B9", 9.0 / (total + 95.0));
        assert_eq!(evaluated_by(&mut book, |book| book.undo().unwrap()), all);
        assert_number(&book, "B9", 9.0 / total);

        book.insert_rows(SHEET, RowIdx::new(9).unwrap(), 1).unwrap();
        assert_eq!(evaluated_by(&mut book, write("D1", "8")), 0);
        book.set_input(SHEET, pos("A10"), "50").unwrap();
        assert_number(&book, "B9", 9.0 / (total + 50.0));
        book.undo().unwrap();
        book.undo().unwrap();
        book.undo().unwrap();
        assert_eq!(evaluated_by(&mut book, write("D9", "7")), 0);
        book = saved_and_opened(&book, &path);
    }
}
