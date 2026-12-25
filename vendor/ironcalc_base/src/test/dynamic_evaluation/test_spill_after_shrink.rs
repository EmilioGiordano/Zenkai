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

// Each of these spills keeps blocking the formula above it, and may shrink in every round.
#[test]
fn spills_of_a_random_size_do_not_repeat_the_evaluation_without_end() {
    const PAIRS: u64 = 20;
    let mut model = new_empty_model();
    for pair in 0..PAIRS {
        model._set(
            &format!("C{}", 3 * pair + 2),
            "=SEQUENCE(1,RANDBETWEEN(2,5))",
        );
    }
    model.evaluate();
    for pair in 0..PAIRS {
        model._set(&format!("D{}", 3 * pair + 1), "=SEQUENCE(2)");
    }
    let before = model.formula_evaluations();
    model.evaluate();
    let evaluations = model.formula_evaluations() - before;
    assert!(evaluations <= (PAIRS + 1) * 2 * PAIRS, "{evaluations}");
    for pair in 0..PAIRS {
        assert_eq!(model._get_text(&format!("D{}", 3 * pair + 1)), "#SPILL!");
    }
}

// Each spill shrinks only once the formula above it has room, so each needs its own round.
#[test]
fn a_chain_of_spills_that_shrink_one_after_the_other_settles_at_once() {
    const LINKS: i32 = 5;
    let mut model = new_empty_model();
    model._set("A1", "3");
    for link in 0..LINKS {
        let size = if link == 0 {
            "A1".to_string()
        } else {
            format!("IF(ISERROR(D{}),3,A1)", 3 * link - 2)
        };
        model._set(
            &format!("C{}", 3 * link + 2),
            &format!("=SEQUENCE(1,{size})"),
        );
    }
    model.evaluate();
    model._set("A1", "1");
    for link in 0..LINKS {
        model._set(&format!("D{}", 3 * link + 1), "=SEQUENCE(2)");
    }
    model.evaluate();
    for link in 0..LINKS {
        assert_eq!(model._get_text(&format!("D{}", 3 * link + 1)), "1");
        assert_eq!(model._get_text(&format!("D{}", 3 * link + 2)), "2");
    }
}
