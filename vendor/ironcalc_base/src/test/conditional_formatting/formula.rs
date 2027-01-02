#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRule, CfRuleInput},
    test::util::{edits_of, new_empty_model},
};

use super::{red_at, red_rows};

// Periodic table of the first 10 elements (atomic number, symbol, atomic mass):
//   row  1 → (1,  "H",  1.008)   Hydrogen
//   row  2 → (2,  "He", 4.003)   Helium
//   row  3 → (3,  "Li", 6.941)   Lithium
//   row  4 → (4,  "Be", 9.012)   Beryllium
//   row  5 → (5,  "B",  10.81)   Boron
//   row  6 → (6,  "C",  12.011)  Carbon
//   row  7 → (7,  "N",  14.007)  Nitrogen
//   row  8 → (8,  "O",  15.999)  Oxygen
//   row  9 → (9,  "F",  18.998)  Fluorine
//   row 10 → (10, "Ne", 20.180)  Neon
//
// Columns: A = atomic number, B = symbol, C = atomic mass

fn model_with_elements() -> crate::Model<'static> {
    let mut model = new_empty_model();
    let data: &[(i32, &str, &str)] = &[
        (1, "H", "1.008"),
        (2, "He", "4.003"),
        (3, "Li", "6.941"),
        (4, "Be", "9.012"),
        (5, "B", "10.81"),
        (6, "C", "12.011"),
        (7, "N", "14.007"),
        (8, "O", "15.999"),
        (9, "F", "18.998"),
        (10, "Ne", "20.180"),
    ];
    for (row, (num, sym, mass)) in data.iter().enumerate() {
        let r = row as i32 + 1;
        model.set_user_input(0, r, 1, num.to_string()).unwrap();
        model.set_user_input(0, r, 2, sym.to_string()).unwrap();
        model.set_user_input(0, r, 3, mass.to_string()).unwrap();
    }
    model.evaluate();
    model
}

// ---------------------------------------------------------------------------
// Rule stored correctly
// ---------------------------------------------------------------------------

#[test]
fn test_formula_rule_stored() {
    let mut model = new_empty_model();
    model
        .add_conditional_formatting(
            0,
            "A1:A10",
            CfRuleInput::Formula {
                formula: "=$A1>5".to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    let list = model.get_conditional_formatting_list(0).unwrap();
    assert!(matches!(list[0].cf_rule, CfRule::Formula { .. }));
}

// ---------------------------------------------------------------------------
// Simple absolute formula: highlight cells where the value in column A > 5
// (formula =$A1>5 applied to A1:C10)
// ---------------------------------------------------------------------------

#[test]
fn test_formula_absolute_column_highlights_correct_rows() {
    let mut model = model_with_elements();
    // =$A1>5 on A1:A10 — highlights rows where atomic number > 5 (rows 6..10)
    model
        .add_conditional_formatting(
            0,
            "A1:A10",
            CfRuleInput::Formula {
                formula: "=$A1>5".to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();

    for row in 6..=10 {
        assert!(
            red_at(&model, row, 1),
            "row {row} (atomic# {row}) should be highlighted"
        );
    }
    for row in 1..=5 {
        assert!(
            !red_at(&model, row, 1),
            "row {row} (atomic# {row}) should not be highlighted"
        );
    }
}

// ---------------------------------------------------------------------------
// Relative-row reference: =$A1>5 spans both columns A and B (C2:D10-style).
// The formula moves row-by-row but the $A column is fixed.
// ---------------------------------------------------------------------------

#[test]
fn test_formula_relative_row_across_columns() {
    let mut model = model_with_elements();
    // Apply =$A1>5 over A1:B10 — both columns should track column A's value per row.
    model
        .add_conditional_formatting(
            0,
            "A1:B10",
            CfRuleInput::Formula {
                formula: "=$A1>5".to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();

    // Rows 6–10: both A and B columns should be red (formula checks $A of same row)
    for row in 6..=10 {
        assert!(red_at(&model, row, 1), "A{row} should be highlighted");
        assert!(
            red_at(&model, row, 2),
            "B{row} should be highlighted (same row check via $A)"
        );
    }
    // Rows 1–5: neither column
    for row in 1..=5 {
        assert!(!red_at(&model, row, 1), "A{row} should not be highlighted");
        assert!(!red_at(&model, row, 2), "B{row} should not be highlighted");
    }
}

// ---------------------------------------------------------------------------
// Cross-column reference: =$C1>10 highlights cells in A where atomic mass > 10.
// Atomic masses > 10: rows 5 (10.81), 6 (12.011), 7 (14.007), 8 (15.999),
//                     9 (18.998), 10 (20.180)
// ---------------------------------------------------------------------------

#[test]
fn test_formula_cross_column_reference() {
    let mut model = model_with_elements();
    model
        .add_conditional_formatting(
            0,
            "A1:A10",
            CfRuleInput::Formula {
                formula: "=$C1>10".to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();

    // Rows 5–10: atomic mass > 10
    for row in 5..=10 {
        assert!(
            red_at(&model, row, 1),
            "row {row} (mass > 10) should be highlighted"
        );
    }
    // Rows 1–4: atomic mass <= 10
    for row in 1..=4 {
        assert!(
            !red_at(&model, row, 1),
            "row {row} (mass <= 10) should not be highlighted"
        );
    }
}

// ---------------------------------------------------------------------------
// Fully absolute formula: =$A$1>0 — always evaluates A1, which is 1 > 0 = TRUE.
// Every cell in the range should be highlighted.
// ---------------------------------------------------------------------------

#[test]
fn test_formula_fully_absolute_always_true() {
    let mut model = model_with_elements();
    model
        .add_conditional_formatting(
            0,
            "A1:A10",
            CfRuleInput::Formula {
                formula: "=$A$1>0".to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();

    for row in 1..=10 {
        assert!(
            red_at(&model, row, 1),
            "row {row} should be highlighted (A1=1>0 is always true)"
        );
    }
}

// ---------------------------------------------------------------------------
// String equality formula: =$B1="C" highlights the Carbon row (row 6).
// ---------------------------------------------------------------------------

#[test]
fn test_formula_string_equality() {
    let mut model = model_with_elements();
    model
        .add_conditional_formatting(
            0,
            "A1:A10",
            CfRuleInput::Formula {
                formula: r#"=$B1="C""#.to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();

    assert!(
        red_at(&model, 6, 1),
        "row 6 (Carbon, symbol C) should be highlighted"
    );
    for row in [1, 2, 3, 4, 5, 7, 8, 9, 10] {
        assert!(
            !red_at(&model, row, 1),
            "row {row} should not be highlighted"
        );
    }
}

// ---------------------------------------------------------------------------
// Formula returning FALSE never applies.
// ---------------------------------------------------------------------------

#[test]
fn test_formula_always_false_no_highlight() {
    let mut model = model_with_elements();
    model
        .add_conditional_formatting(
            0,
            "A1:A10",
            CfRuleInput::Formula {
                formula: "=FALSE()".to_string(),
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();

    for row in 1..=10 {
        assert!(
            !red_at(&model, row, 1),
            "no row should be highlighted with FALSE formula"
        );
    }
}

// COUNT gives 0 for an error, which would make the first rule true.
#[test]
fn test_formula_with_a_refused_array_does_not_highlight() {
    let rules = [
        ("A1:A3", "=COUNT(SEQUENCE(99))=0"),
        ("B1:B3", "=ISERROR(SUM(SEQUENCE(99)))"),
        ("C1:C3", "=COUNT(SEQUENCE(IF(ROW()=2,99,1)))<9"),
    ];
    let mut model = new_empty_model();
    model.max_array_bytes = 1000;
    for (range, formula) in rules {
        let rule = CfRuleInput::Formula {
            formula: formula.to_string(),
            format: super::red_fill(),
            stop_if_true: false,
        };
        model.add_conditional_formatting(0, range, rule).unwrap();
    }
    model.evaluate();
    for row in 1..=3 {
        assert!(!red_at(&model, row, 1), "row {row}");
        assert!(red_at(&model, row, 2), "row {row}");
        assert_eq!(red_at(&model, row, 3), row != 2, "row {row}");
    }
}

fn model_with_formula_rule(formula: &str) -> crate::Model<'static> {
    let mut model = new_empty_model();
    model.new_sheet();
    let rule = CfRuleInput::Formula {
        formula: formula.to_string(),
        format: super::red_fill(),
        stop_if_true: false,
    };
    model.add_conditional_formatting(0, "A1:A3", rule).unwrap();
    model
}

#[test]
fn a_formula_that_gives_a_one_cell_reference_is_as_true_as_its_cell() {
    for formula in super::ONE_CELL_REFERENCES {
        let mut model = model_with_formula_rule(formula);
        model.evaluate_indexed();
        assert!(red_rows(&model, 3).is_empty(), "{formula}, blank");

        // What Excel formats, each after the one before.
        for (value, is_formatted) in [
            ("TRUE", true),
            ("FALSE", false),
            ("5", true),
            ("0", false),
            ("-1", true),
            ("abc", false),
            ("1", true),
            ("=1/0", false),
            ("TRUE", true),
            ("", false),
        ] {
            for sheet in [0, 1] {
                model
                    .set_user_input(sheet, 1, 3, value.to_string())
                    .unwrap();
            }
            model.evaluate_incremental(&edits_of(&[(0, 1, 3), (1, 1, 3)]));
            assert_eq!(
                model.last_recalculation(),
                crate::Recalculation::Incremental
            );
            let expected: &[i32] = if is_formatted { &[1, 2, 3] } else { &[] };
            assert_eq!(red_rows(&model, 3), expected, "{formula}, {value:?}");

            model.evaluate_indexed();
            assert_eq!(red_rows(&model, 3), expected, "{formula}, {value:?}, whole");
        }
    }
}

#[test]
fn a_one_cell_reference_of_a_formula_moves_with_each_row() {
    let mut model = model_with_formula_rule("=OFFSET($A1,0,2)");
    model.set_user_input(0, 1, 3, "1".to_string()).unwrap();
    model.set_user_input(0, 3, 3, "TRUE".to_string()).unwrap();
    model.evaluate();
    assert_eq!(red_rows(&model, 3), [1, 3]);
}

#[test]
fn a_one_cell_reference_follows_the_choice_and_the_cells_it_is_made_from() {
    let mut model = model_with_formula_rule("=CHOOSE($D$1,$C1,$C$4)");
    model.set_user_input(0, 1, 4, "1".to_string()).unwrap();
    model.set_user_input(0, 2, 3, "TRUE".to_string()).unwrap();
    model.evaluate_indexed();
    assert_eq!(red_rows(&model, 3), [2]);

    for (row, column, value, expected) in [
        (3, 3, "7", &[2, 3][..]),
        (4, 3, "TRUE", &[2, 3]),
        (1, 4, "2", &[1, 2, 3]),
        (4, 3, "0", &[]),
        (1, 4, "1", &[2, 3]),
        (2, 3, "", &[3]),
    ] {
        model
            .set_user_input(0, row, column, value.to_string())
            .unwrap();
        model.evaluate_incremental(&edits_of(&[(0, row, column)]));
        assert_eq!(
            model.last_recalculation(),
            crate::Recalculation::Incremental
        );
        assert_eq!(
            red_rows(&model, 3),
            expected,
            "{value:?} in {row}, {column}"
        );
    }
}
