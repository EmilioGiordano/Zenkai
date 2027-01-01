use std::ops::RangeInclusive;

use ironcalc::base::{Recalculation, UserModel};
use proptest::prelude::*;
use proptest::sample::Index;
use zenkai_types::{CellPos, SheetId};

use super::DATA;
use super::landed_formula::first_read;
use super::sheets::{Case, OTHER, case};
use super::state::SheetState;
use crate::model::position;
use crate::workbook::{Engine, Workbook};

// Every cell of every sheet with its result, and the same after evaluating all of them.
fn results(book: &Workbook) -> (Vec<String>, Vec<String>) {
    let model = book.model.get_model();
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    let values = |model: &ironcalc::base::Model| {
        (0..)
            .zip(&model.workbook.worksheets)
            .flat_map(|(sheet, worksheet)| {
                worksheet.sheet_data.iter().map(move |(row, column, _)| {
                    let value = model.get_cell_value_by_index(sheet, row, column).unwrap();
                    format!("{sheet} {row} {column} {value:?}")
                })
            })
            .collect::<Vec<_>>()
    };
    (values(model), values(fresh.get_model()))
}

// Where to type: a cell of the range, and one that a formula in the range reads now.
#[derive(Clone, Debug)]
struct Typed {
    row: Index,
    column: Index,
    formula: Index,
}

fn typed() -> impl Strategy<Value = Typed> {
    (any::<Index>(), any::<Index>(), any::<Index>()).prop_map(|(row, column, formula)| Typed {
        row,
        column,
        formula,
    })
}

impl Typed {
    fn in_range(&self, case: &Case) -> CellPos {
        let (rows, columns) = case.lines();
        let at = |index: &Index, lines: RangeInclusive<i32>| {
            let first = *lines.start();
            first + i32::try_from(index.index(lines.count())).unwrap()
        };
        position(at(&self.row, rows), at(&self.column, columns))
    }

    fn read_by_a_formula(&self, case: &Case, book: &Workbook) -> Option<(SheetId, CellPos)> {
        let (rows, columns) = case.lines();
        let read: Vec<_> = SheetState::of(book, DATA)
            .cells
            .iter()
            .filter(|((row, column), _)| rows.contains(row) && columns.contains(column))
            .filter_map(|((row, column), cell)| {
                let (sheet, row, column) = first_read(cell.formula.as_ref()?, *row, *column)?;
                let sheet = if sheet == "Other" { OTHER } else { DATA };
                Some((sheet, position(row, column)))
            })
            .collect();
        (!read.is_empty()).then(|| *self.formula.get(&read))
    }

    // Each on its own, for the first to leave nothing that the second then puts right.
    fn assert_recalculated(&self, case: &Case, book: &mut Workbook, step: &str) {
        let read = self.read_by_a_formula(case, book);
        for (sheet, at) in read.into_iter().chain([(DATA, self.in_range(case))]) {
            let depth = book.undo_depth();
            book.set_input(sheet, at, "77").unwrap();
            let (kept, evaluated) = results(book);
            assert_eq!(kept, evaluated, "{at} of sheet {} typed {step}", sheet.0);
            book.undo().unwrap();
            assert_eq!(book.undo_depth(), depth);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_its_undo_and_its_redo_recalculate_as_a_full_evaluation(
        case in case(),
        typed in typed(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let depth = book.undo_depth();
        case.sort(&mut book).unwrap();
        let (kept, evaluated) = results(&book);
        prop_assert_eq!(kept, evaluated, "after the sort");
        typed.assert_recalculated(&case, &mut book, "after the sort");
        if book.undo_depth() == depth {
            return Ok(());
        }
        book.undo().unwrap();
        book.redo().unwrap();
        let (kept, evaluated) = results(&book);
        prop_assert_eq!(kept, evaluated, "after the redo");
        typed.assert_recalculated(&case, &mut book, "after the redo");
        book.undo().unwrap();
        let (kept, evaluated) = results(&book);
        prop_assert_eq!(kept, evaluated, "after the undo");
        typed.assert_recalculated(&case, &mut book, "after the undo");
    }
}
