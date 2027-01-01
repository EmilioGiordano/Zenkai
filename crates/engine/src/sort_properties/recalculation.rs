use proptest::prelude::*;

use ironcalc::base::{Recalculation, UserModel};

use super::sheets::case;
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

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_its_undo_and_its_redo_recalculate_as_a_full_evaluation(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        case.sort(&mut book).unwrap();
        let (kept, evaluated) = results(&book);
        prop_assert_eq!(kept, evaluated, "after the sort");
        book.undo().unwrap();
        let (kept, evaluated) = results(&book);
        prop_assert_eq!(kept, evaluated, "after the undo");
        book.redo().unwrap();
        let (kept, evaluated) = results(&book);
        prop_assert_eq!(kept, evaluated, "after the redo");
    }
}
