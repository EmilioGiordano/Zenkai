#![allow(clippy::unwrap_used)]

use crate::test::util::{edits_of, new_empty_model};
use crate::{Model, Recalculation, UserModel};

fn set(model: &mut Model, cell: &str, value: &str) -> (u32, i32, i32) {
    model._set(cell, value);
    let r = model._parse_reference(cell);
    (r.sheet, r.row, r.column)
}

#[test]
fn only_dependents_are_recalculated() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "=A1*2");
    model._set("A3", "=A2+1");
    model._set("B1", "=SUM(A1:A3)");
    model._set("C1", "=10");
    model.evaluate_indexed();
    let edited = set(&mut model, "A1", "5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model._get_text("A2"), "10");
    assert_eq!(model._get_text("A3"), "11");
    assert_eq!(model._get_text("B1"), "26");
}

#[test]
fn edited_formulas_and_volatile_ones() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "2");
    model._set("C1", "=A1");
    model._set("D1", "=INDIRECT(\"B1\")*10");
    model.evaluate_indexed();
    let edited = set(&mut model, "C1", "=B1+100");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("C1"), "102");
    let edited = set(&mut model, "B1", "3");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("C1"), "103");
    assert_eq!(
        model._get_text("D1"),
        "30",
        "INDIRECT is always recalculated"
    );
    let edited = set(&mut model, "A1", "50");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("C1"), "103", "A1 no longer feeds C1");
}

#[test]
fn the_range_to_add_is_read_in_the_shape_of_the_criteria_range() {
    let mut model = new_empty_model();
    model._set("A3", "x");
    model._set("B3", "7");
    model._set("C1", "=SUMIF(A1:A3,\"x\",B1:B2)");
    model.evaluate_indexed();
    assert_eq!(model._get_text("C1"), "7");
    let edited = set(&mut model, "B3", "9");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("C1"), "9");
}

#[test]
fn wide_and_tall_ranges() {
    let mut model = new_empty_model();
    model._set("A1", "=SUM(B2:CZ3)");
    model._set("A2", "=SUM(B:B)");
    model._set("A3", "=SUM($B$2:B3)");
    model.evaluate_indexed();
    let edited = set(&mut model, "CY3", "4");
    model.evaluate_incremental(&edits_of(&[edited]));
    let edited = set(&mut model, "B3", "5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model._get_text("A1"), "9");
    assert_eq!(model._get_text("A2"), "5");
    assert_eq!(model._get_text("A3"), "5");
}

#[test]
fn nested_ranges_past_the_visit_limit_evaluate_everything() {
    let mut model = new_empty_model();
    model._set("B1", "1");
    for row in 2..=3000 {
        let previous = row - 1;
        model._set(
            &format!("B{row}"),
            &format!("=IF(FALSE,SUM($B$1:B{previous}),B{previous})"),
        );
    }
    model.evaluate_indexed();
    let edited = set(&mut model, "B1", "7");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Full);
    assert_eq!(model._get_text("B3000"), "7");
}

#[test]
fn wide_ranges_walked_past_the_visit_limit_evaluate_everything() {
    let mut model = new_empty_model();
    for row in 1..=2100 {
        model._set(&format!("AB{row}"), "=SUM($A$1:$Z$1)");
    }
    model.evaluate_indexed();
    let few: Vec<(u32, i32, i32)> = (29..39).map(|column| (0, 1, column)).collect();
    for &(sheet, row, column) in &few {
        model
            .set_user_input(sheet, row, column, "1".to_string())
            .unwrap();
    }
    model.evaluate_incremental(&edits_of(&few));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    let many: Vec<(u32, i32, i32)> = (29..2129).map(|column| (0, 1, column)).collect();
    for &(sheet, row, column) in &many {
        model
            .set_user_input(sheet, row, column, "2".to_string())
            .unwrap();
    }
    model.evaluate_incremental(&edits_of(&many));
    assert_eq!(model.last_recalculation(), Recalculation::Full);
    assert_eq!(model._get_text("AB2100"), "0");
}

#[test]
fn circular_reference_made_by_an_edit() {
    let mut model = new_empty_model();
    model._set("A1", "=B1+1");
    model._set("B1", "1");
    model.evaluate_indexed();
    let edited = set(&mut model, "B1", "=A1");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Full);
    assert_eq!(model._get_text("A1"), "#CIRC!");
    let edited = set(&mut model, "B1", "4");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("A1"), "5");
    let edited = set(&mut model, "B1", "6");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model._get_text("A1"), "7");
}

#[test]
fn full_evaluations_counts_only_full_evaluations() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "=A1*2");
    model.evaluate_indexed();
    let counted = model.full_evaluations();
    assert!(counted > 0);
    let edited = set(&mut model, "A1", "5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model.full_evaluations(), counted);
    model.evaluate();
    assert_eq!(model.full_evaluations(), counted + 1);
    let edited = set(&mut model, "B1", "=SEQUENCE(2)");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Full);
    assert_eq!(model.full_evaluations(), counted + 2);
}

#[test]
fn formula_evaluations_counts_only_those_an_edit_reaches() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "=A1*2");
    model._set("C1", "=B1+1");
    model._set("D1", "=E1");
    model.evaluate_indexed();
    let counted = model.formula_evaluations();
    let edited = set(&mut model, "A1", "5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.formula_evaluations(), counted + 2);
    let edited = set(&mut model, "F9", "5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.formula_evaluations(), counted + 2);
}

#[test]
fn formula_evaluations_counts_each_formula_reached_once() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "=A1*2");
    model._set("A3", "=A2+A2");
    model._set("B1", "=10");
    model.evaluate_indexed();
    let counted = model.formula_evaluations();
    let edited = set(&mut model, "A1", "5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.formula_evaluations(), counted + 2);
    model.evaluate();
    assert_eq!(model.formula_evaluations(), counted + 5);
}

#[test]
fn spills_fall_back_to_a_full_evaluation() {
    let mut model = new_empty_model();
    model._set("A1", "3");
    model._set("B1", "=SEQUENCE(A1)");
    model._set("C1", "=SUM(B1:B5)");
    model.evaluate_indexed();
    assert_eq!(model._get_text("C1"), "6");
    let edited = set(&mut model, "A1", "4");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Full);
    assert_eq!(model._get_text("C1"), "10");
    let edited = set(&mut model, "B3", "x");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("B1"), "#SPILL!");
    let edited = set(&mut model, "D1", "1");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(
        model.last_recalculation(),
        Recalculation::Full,
        "a blocked spill may unblock"
    );
}

#[test]
fn dynamic_formulas_that_give_one_value_are_incremental() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "-2");
    model._set("B1", "=SUM(ABS(A1:A2))");
    model._set("C1", "=B1*10");
    model.evaluate_indexed();
    assert_eq!(model._get_cell("B1").dynamic_range(), Some((1, 1)));
    assert_eq!(model._get_text("C1"), "30");
    let edited = set(&mut model, "A2", "-5");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model._get_text("B1"), "6");
    assert_eq!(model._get_text("C1"), "60");
    let edited = set(&mut model, "D1", "=MAX(ABS(A1:A2))");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model._get_text("D1"), "5");
}

#[test]
fn a_choice_that_starts_to_spill_is_evaluated_in_full() {
    let mut model = new_empty_model();
    model._set("A1", "=F3");
    model._set("C1", "7");
    model._set("C2", "8");
    model._set("E1", "0");
    model._set("F2", "=SWITCH(E1,1,C1:C2,5)");
    model.evaluate_indexed();
    assert_eq!(model._get_text("F2"), "5");
    let edited = set(&mut model, "E1", "1");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Full);
    assert_eq!(model._get_text("F2"), "7");
    assert_eq!(model._get_text("A1"), "8");
    let edited = set(&mut model, "E1", "0");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model._get_text("F2"), "5");
    assert_eq!(model._get_text("A1"), "0");
}

#[test]
fn user_model_edits_undo_and_redo_are_incremental() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 2, 1, "=A1*2").unwrap();
    model.set_user_input(0, 1, 1, "4").unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "8");
    model.undo().unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "2");
    model.redo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "8");
}

#[test]
fn empty_formula_result_matches_a_full_evaluation() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 3, "=ISBLANK(B1)").unwrap();
    model.set_user_input(0, 1, 2, "=A1").unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    for column in 1..=3 {
        assert_eq!(
            model.get_formatted_cell_value(0, 1, column).unwrap(),
            fresh.get_formatted_cell_value(0, 1, column).unwrap()
        );
    }
    assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "FALSE");
}

#[test]
fn hiding_rows_recalculates_subtotals_incrementally() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 2, 1, "2").unwrap();
    model
        .set_user_input(0, 1, 2, "=SUBTOTAL(109,A1:A2)")
        .unwrap();
    model.set_rows_hidden(0, 2, 2, true).unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "1");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "3");
    model.redo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "1");
    model.set_columns_hidden(0, 1, 1, true).unwrap();
    model.set_user_input(0, 3, 3, "x").unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
}

#[test]
fn structural_changes_evaluate_the_whole_workbook() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.new_sheet().unwrap();
    model.set_user_input(1, 1, 1, "=Sheet1!A1+1").unwrap();
    assert_eq!(model.get_model().last_recalculation(), Recalculation::Full);
    model.delete_sheet(0).unwrap();
    model.set_user_input(0, 2, 1, "2").unwrap();
    assert_eq!(model.get_model().last_recalculation(), Recalculation::Full);
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "#REF!");
}

#[test]
fn paused_edits_are_recalculated_together() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 2, "=A1+A2").unwrap();
    model.set_user_input(0, 3, 3, "0").unwrap();
    model.pause_evaluation();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 2, 1, "2").unwrap();
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "3");
}
