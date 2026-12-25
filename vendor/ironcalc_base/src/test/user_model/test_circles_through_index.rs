#![allow(clippy::unwrap_used)]

// A circle through `A1:INDEX(C1:C3,n)` is made of the cells the range covers, not of all those it
// could: one it never reads may hold anything in the file.

use super::test_circular_values::{assert_as_evaluated_whole, opened, stored, text, Entry};
use crate::expressions::token::Error;
use crate::types::{ArrayKind, Cell, FormulaValue, SpillValue};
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
        "SUM(A1:INDEX(C:C,COUNTA(H:H)))",
        "COUNTIFS(A1:INDEX(C1:C3,1),\">0\",A1:INDEX(C1:C3,1),\"<9\")",
    ] {
        let model = opened(seed_with(read, &[(1, 8, "1", None)]));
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
        "SUM(A1:INDEX(C1:C3,F5))",
    ] {
        let volatile = [
            (4, 6, "=IFERROR(OFFSET(D1,0,0)*0+1,1)", Some(1.0)),
            (5, 6, "=1+0*RAND()", Some(1.0)),
        ];
        let model = opened(seed_with(read, &volatile));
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

// The usual way to write a list that grows. Its end counts the circle, so all of column A does.
#[test]
fn a_range_to_the_last_cell_of_its_own_column_keeps_the_values() {
    let model = opened(stored(&[
        (1, 1, "=D1", Some(5.0)),
        (2, 1, "7", None),
        (1, 4, "=SUM(A1:INDEX(A:A,COUNTA(A:A)))", Some(5.0)),
        (2, 2, "=D1+1", None),
    ]));
    assert_eq!(text(&model, 1, 1), "5");
    assert_eq!(text(&model, 1, 4), "5");
    assert_eq!(text(&model, 2, 2), "6");
    assert_as_evaluated_whole(&model);
}

// H2 is 1 while the circle shows the error and 3 once it has its numbers. Nothing tells that G1
// reads the circle through it.
#[test]
fn an_end_that_an_array_moves_with_the_circle_counts_every_cell_it_could_cover() {
    // Its cells as the import gives them, H2 being one of the array.
    let with_array = |mut seed: Model<'static>, formula: &str, kind: ArrayKind, value: f64| {
        seed.set_user_array_formula(0, 1, 8, 1, 2, formula).unwrap();
        let data = &mut seed.workbook.worksheets[0].sheet_data;
        let Some(Cell::ArrayFormula(anchor)) = data.get_mut(1, 8) else {
            panic!("H1 is no array");
        };
        anchor.kind = kind;
        anchor.v = FormulaValue::Number(value);
        let filled = Cell::new_spill_cell(0, (1, 8), SpillValue::Number(value));
        data.insert(2, 8, filled);
        opened(seed)
    };
    let read = "SUM(A1:INDEX(C1:C3,G1))";
    let array = "=IF(ISERROR(A1),{1;1},{3;3})";
    for kind in [ArrayKind::Cse, ArrayKind::Dynamic] {
        let seed = seed_with(read, &[(1, 7, "=H2", Some(3.0))]);
        let model = with_array(seed, array, kind, 3.0);
        assert_eq!(shown(&model), CIRCULAR);
        assert_eq!(text(&model, 1, 8), "1");
        assert_eq!(text(&model, 2, 8), "1");
    }
    let numbers = stored(&[
        (1, 1, "=D1", Some(5.0)),
        (1, 4, "=SUM(A1:INDEX(C1:C3,G1))", Some(5.0)),
        (1, 7, "=H2", Some(3.0)),
    ]);
    let model = with_array(numbers, array, ArrayKind::Cse, 3.0);
    assert_eq!(text(&model, 1, 4), "5");
    assert_eq!(text(&model, 2, 8), "3");

    let seed = seed_with(read, &[(1, 7, "=H2", Some(1.0))]);
    let model = with_array(seed, "={1;1}", ArrayKind::Cse, 1.0);
    assert_eq!(shown(&model), KEPT);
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
