#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::UserModel;

// A formula blocked by a spill is evaluated again when that spill gets smaller in the same
// evaluation, whichever of the two comes first.

//         ║    B   |            C          |       D      |
// ════════╬════════╪═══════════════════════╪══════════════╪
//    5    ║ 3 to 1 |                       |              |
//    7    ║        |                       | =SEQUENCE(2) |
//    8    ║        | =SEQUENCE(1,B5)       |              |
#[test]
fn a_formula_spills_once_the_spill_after_it_shrinks() {
    let mut model = new_empty_model();
    model._set("B5", "3");
    model._set("C8", "=SEQUENCE(1,B5)");
    model.evaluate();
    assert_eq!(model._get_text("E8"), "3");

    model._set("B5", "1");
    model._set("D7", "=SEQUENCE(2)");
    model._set("A1", "=SUM(D7:D8)");
    model.evaluate();
    assert_eq!(model._get_text("D7"), "1");
    assert_eq!(model._get_text("D8"), "2");
    assert_eq!(model._get_text("E8"), "");
    assert_eq!(model._get_text("A1"), "3");
}

#[test]
fn a_formula_stays_blocked_by_a_spill_that_still_covers_its_cells() {
    let mut model = new_empty_model();
    model._set("B5", "4");
    model._set("C8", "=SEQUENCE(1,B5)");
    model.evaluate();

    model._set("B5", "3");
    model._set("D7", "=SEQUENCE(2)");
    model.evaluate();
    assert_eq!(model._get_text("D7"), "#SPILL!");
    assert_eq!(model._get_text("D8"), "2");
    assert_eq!(model._get_text("E8"), "3");
    assert_eq!(model._get_text("F8"), "");
}

// C8 gets smaller because D7 is blocked, so it wants its cells back once D7 has spilled.
#[test]
fn a_spill_that_shrinks_because_of_the_formula_it_blocks_ends_blocked() {
    let mut model = new_empty_model();
    model._set("C8", "=SEQUENCE(1,IF(ISERROR(D7),1,3))");
    model.evaluate();
    assert_eq!(model._get_text("E8"), "3");

    model._set("D7", "=SEQUENCE(2)");
    model.evaluate();
    for _ in 0..2 {
        assert_eq!(model._get_text("D7"), "1");
        assert_eq!(model._get_text("D8"), "2");
        assert_eq!(model._get_text("C8"), "#SPILL!");
        model.evaluate();
    }
}

#[test]
fn formulas_entered_over_a_range_spill_past_the_one_they_shrink() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model
        .set_user_input(0, 8, 3, "=SEQUENCE(1,MAX(1,MIN(3,B5)))")
        .unwrap();
    model.set_user_input(0, 4, 5, "2").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 8, 5), Ok("3".to_string()));

    model.pause_evaluation();
    for row in 5..=7 {
        for column in 1..=4 {
            let formula = format!("=SEQUENCE($E{})", row - 3);
            model.set_user_input(0, row, column, &formula).unwrap();
        }
    }
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(model.get_formatted_cell_value(0, 7, 4), Ok("1".to_string()));
    assert_eq!(model.get_formatted_cell_value(0, 8, 4), Ok("2".to_string()));
    assert_eq!(
        model.get_formatted_cell_value(0, 7, 3),
        Ok("#SPILL!".to_string())
    );
}
