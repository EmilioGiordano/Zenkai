#![allow(clippy::unwrap_used)]

// A circle through `A1:INDEX(C1:C3,n)` is made of the cells the range covers, not of all those it
// could: one it never reads may hold anything in the file.

use super::test_circular_values::{assert_as_evaluated_whole, opened, stored, text, Entry};
use crate::expressions::token::Error;
use crate::types::FormulaValue;
use crate::{Model, UserModel};

// A1 and D1 are a circle through `read`, which covers cells of A1:C3. B2 holds an error and B3 no
// value; both read the circle.
fn seed_with(read: &str, others: &[Entry]) -> Model<'static> {
    let through = format!("={read}");
    let mut cells = vec![
        (1, 1, "=D1", Some(5.0)),
        (1, 4, through.as_str(), Some(5.0)),
        (2, 2, "=D1+\"x\"", Some(0.0)),
        (3, 2, "=D1+1", None),
        (1, 6, "=F2*1", Some(1.0)),
        (2, 6, "1", None),
        (3, 6, "=IF(D1>0,1,1)", Some(1.0)),
        (4, 6, "=IFERROR(OFFSET(D1,0,0)*0+1,1)", Some(1.0)),
    ];
    cells.extend_from_slice(others);
    let mut seed = stored(&cells);
    let data = &mut seed.workbook.worksheets[0].sheet_data;
    let cell = data.get_mut(2, 2).unwrap();
    *cell.formula_value_mut().unwrap() =
        FormulaValue::error(Error::VALUE, "Sheet1!B2".to_string(), String::new());
    seed
}

// A1, D1, B2 and B3.
fn shown(model: &UserModel) -> [String; 4] {
    [(1, 1), (1, 4), (2, 2), (3, 2)].map(|(row, column)| text(model, row, column))
}

const KEPT: [&str; 4] = ["5", "5", "#VALUE!", "6"];
const CIRCULAR: [&str; 4] = ["#CIRC!"; 4];

#[test]
fn a_cell_the_range_does_not_reach_is_no_part_of_the_circle() {
    for read in [
        "SUM(A1:INDEX(C1:C3,1))",
        "SUM(INDEX(C1:C3,1):A1)",
        "SUM(INDEX(A1:A3,1):INDEX(C1:C3,1))",
        "SUM(A1:INDEX(C1:C3,F1))",
        "SUM(A1:INDEX(C1:C3,MATCH(1,F1:F2,0)))",
        "SUM(A1:INDEX(C1:C3,1),A1:INDEX(B1:B3,F2))",
        "COUNTIFS(A1:INDEX(C1:C3,1),\">0\",A1:INDEX(C1:C3,1),\"<9\")",
    ] {
        let model = opened(seed_with(read, &[]));
        assert_eq!(shown(&model), KEPT, "{read}");
        assert_as_evaluated_whole(&model);
    }
}

#[test]
fn a_circle_that_reads_a_cell_without_a_value_is_circular() {
    for read in [
        "SUM(A1:INDEX(C1:C3,2))",
        "SUM(A1:INDEX(C1:C3,3))",
        "SUM(INDEX(A1:A3,1):INDEX(C1:C3,F1+1))",
    ] {
        let model = opened(seed_with(read, &[]));
        assert_eq!(shown(&model), CIRCULAR, "{read}");
        assert_as_evaluated_whole(&model);
    }
}

// Where the range ends depends on values the circle has not got back yet, so every cell it could
// cover counts.
#[test]
fn an_end_that_moves_with_the_circle_counts_every_cell_it_could_cover() {
    for read in [
        "SUM(A1:INDEX(C1:C3,IF(A1>0,1,1)))",
        "SUM(A1:INDEX(C1:C3,F3))",
        "SUM(A1:INDEX(C1:C3,IFERROR(F3,1)))",
        "SUM(A1:INDEX(C1:C3,1+0*RAND()))",
        "SUM(A1:INDEX(C1:C3,F4))",
    ] {
        let model = opened(seed_with(read, &[]));
        assert_eq!(shown(&model), CIRCULAR, "{read}");
    }
    let model = opened(stored(&[
        (1, 1, "=D1", Some(5.0)),
        (1, 4, "=SUM(A1:INDEX(C1:C3,F3))", Some(5.0)),
        (2, 2, "=D1+1", Some(6.0)),
        (3, 6, "=IF(D1>0,1,1)", Some(1.0)),
    ]));
    assert_eq!(text(&model, 1, 4), "5");
    assert_eq!(text(&model, 2, 2), "6");
    assert_as_evaluated_whole(&model);
}

#[test]
fn a_file_that_asks_for_a_calculation_is_judged_by_what_the_circle_reads() {
    let asking = |mut seed: Model<'static>| {
        seed.workbook.settings.calculation.full_calculation_on_load = true;
        opened(seed)
    };
    let model = asking(seed_with("SUM(A1:INDEX(C1:C3,1))", &[]));
    assert_eq!(shown(&model), KEPT);

    // The 9 is no number of the circle, whose zeros are what a save writes for #CIRC!.
    let model = asking(stored(&[
        (1, 1, "=D1", Some(0.0)),
        (1, 4, "=SUM(A1:INDEX(C1:C3,1))", Some(0.0)),
        (2, 2, "=D1+9", Some(9.0)),
    ]));
    assert_eq!(text(&model, 1, 1), "#CIRC!");
    assert_eq!(text(&model, 1, 4), "#CIRC!");
    let settings = &model.get_model().workbook.settings;
    assert!(!settings.calculation.full_calculation_on_load);
}

#[test]
fn an_edit_of_what_the_range_reads_ends_the_values_until_undone() {
    let mut model = opened(seed_with("SUM(A1:INDEX(C1:C3,1))", &[]));
    model.set_user_input(0, 1, 3, "7").unwrap();
    assert_eq!(shown(&model), CIRCULAR);
    assert_as_evaluated_whole(&model);
    model.undo().unwrap();
    assert_eq!(shown(&model), KEPT);
    assert_as_evaluated_whole(&model);
    model.redo().unwrap();
    assert_eq!(shown(&model), CIRCULAR);
}
