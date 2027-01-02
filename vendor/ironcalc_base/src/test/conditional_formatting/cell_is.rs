#![allow(clippy::unwrap_used)]
use crate::types::Color;

use crate::{
    cf_types::{CfRuleInput, ValueOperator},
    test::util::{edits_of, new_empty_model},
};

// Desktop CPU core counts across generations (powers of two):
//   row 1 →  1  (Intel 4004, single-core)
//   row 2 →  2  (Intel Core Duo, first dual-core)
//   row 3 →  4  (Core 2 Quad)
//   row 4 →  8  (Ryzen 7 1700)
//   row 5 → 16  (Ryzen 9 3950X)
//   row 6 → 32  (Threadripper 2990WX)
//   row 7 → 64  (Threadripper 3990X)
const CORES: [i32; 7] = [1, 2, 4, 8, 16, 32, 64];

fn model_with_cores() -> crate::Model<'static> {
    let mut model = new_empty_model();
    for (i, &v) in CORES.iter().enumerate() {
        model
            .set_user_input(0, i as i32 + 1, 1, v.to_string())
            .unwrap();
    }
    model.evaluate();
    model
}

fn cell_is(operator: ValueOperator, formula: &str, formula2: Option<&str>) -> CfRuleInput {
    CfRuleInput::CellIs {
        operator,
        formula: formula.to_string(),
        formula2: formula2.map(|s| s.to_string()),
        format: super::red_fill(),
        stop_if_true: false,
    }
}

fn is_red(model: &crate::Model<'static>, row: i32) -> bool {
    model
        .get_extended_style_for_cell(0, row, 1)
        .unwrap()
        .style
        .fill
        .color
        == Color::Rgb("#FF0000".to_string())
}

// ---------------------------------------------------------------------------
// Equal / NotEqual
// ---------------------------------------------------------------------------

#[test]
fn test_equal() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A7", cell_is(ValueOperator::Equal, "8", None))
        .unwrap();
    model.evaluate();

    assert!(is_red(&model, 4), "row 4 (8 cores) should match Equal 8");
    for row in [1, 2, 3, 5, 6, 7] {
        assert!(!is_red(&model, row), "row {row} should not match Equal 8");
    }
}

#[test]
fn test_not_equal() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A7", cell_is(ValueOperator::NotEqual, "8", None))
        .unwrap();
    model.evaluate();

    for row in [1, 2, 3, 5, 6, 7] {
        assert!(is_red(&model, row), "row {row} should match NotEqual 8");
    }
    assert!(
        !is_red(&model, 4),
        "row 4 (8 cores) should not match NotEqual 8"
    );
}

// ---------------------------------------------------------------------------
// GreaterThan / GreaterThanOrEqual
// ---------------------------------------------------------------------------

#[test]
fn test_greater_than() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A7", cell_is(ValueOperator::GreaterThan, "8", None))
        .unwrap();
    model.evaluate();

    // rows 5 (16), 6 (32), 7 (64) are > 8
    for row in [5, 6, 7] {
        assert!(is_red(&model, row), "row {row} should match GreaterThan 8");
    }
    for row in [1, 2, 3, 4] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match GreaterThan 8"
        );
    }
}

#[test]
fn test_greater_than_or_equal() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(
            0,
            "A1:A7",
            cell_is(ValueOperator::GreaterThanOrEqual, "8", None),
        )
        .unwrap();
    model.evaluate();

    // rows 4 (8), 5 (16), 6 (32), 7 (64) are >= 8
    for row in [4, 5, 6, 7] {
        assert!(
            is_red(&model, row),
            "row {row} should match GreaterThanOrEqual 8"
        );
    }
    for row in [1, 2, 3] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match GreaterThanOrEqual 8"
        );
    }
}

// ---------------------------------------------------------------------------
// LessThan / LessThanOrEqual
// ---------------------------------------------------------------------------

#[test]
fn test_less_than() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A7", cell_is(ValueOperator::LessThan, "8", None))
        .unwrap();
    model.evaluate();

    // rows 1 (1), 2 (2), 3 (4) are < 8
    for row in [1, 2, 3] {
        assert!(is_red(&model, row), "row {row} should match LessThan 8");
    }
    for row in [4, 5, 6, 7] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match LessThan 8"
        );
    }
}

#[test]
fn test_less_than_or_equal() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(
            0,
            "A1:A7",
            cell_is(ValueOperator::LessThanOrEqual, "8", None),
        )
        .unwrap();
    model.evaluate();

    // rows 1 (1), 2 (2), 3 (4), 4 (8) are <= 8
    for row in [1, 2, 3, 4] {
        assert!(
            is_red(&model, row),
            "row {row} should match LessThanOrEqual 8"
        );
    }
    for row in [5, 6, 7] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match LessThanOrEqual 8"
        );
    }
}

// ---------------------------------------------------------------------------
// Between / NotBetween
// ---------------------------------------------------------------------------

#[test]
fn test_between() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A7", cell_is(ValueOperator::Between, "4", Some("16")))
        .unwrap();
    model.evaluate();

    // rows 3 (4), 4 (8), 5 (16) are in [4, 16]
    for row in [3, 4, 5] {
        assert!(
            is_red(&model, row),
            "row {row} should match Between 4 and 16"
        );
    }
    for row in [1, 2, 6, 7] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match Between 4 and 16"
        );
    }
}

#[test]
fn test_not_between() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(
            0,
            "A1:A7",
            cell_is(ValueOperator::NotBetween, "4", Some("16")),
        )
        .unwrap();
    model.evaluate();

    // rows 1 (1), 2 (2), 6 (32), 7 (64) are outside [4, 16]
    for row in [1, 2, 6, 7] {
        assert!(
            is_red(&model, row),
            "row {row} should match NotBetween 4 and 16"
        );
    }
    for row in [3, 4, 5] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match NotBetween 4 and 16"
        );
    }
}

#[test]
fn inverted_ranges() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A7:A1", cell_is(ValueOperator::NotEqual, "8", None))
        .unwrap();
    model.evaluate();

    for row in [1, 2, 3, 5, 6, 7] {
        assert!(is_red(&model, row), "row {row} should match NotEqual 8");
    }
    assert!(
        !is_red(&model, 4),
        "row 4 (8 cores) should not match NotEqual 8"
    );
}

// ---------------------------------------------------------------------------
// Values other than numbers, compared as Excel's comparison operators compare them
// ---------------------------------------------------------------------------

fn red_at(model: &crate::Model<'static>, row: i32, column: i32) -> bool {
    model
        .get_extended_style_for_cell(0, row, column)
        .unwrap()
        .style
        .fill
        .color
        == Color::Rgb("#FF0000".to_string())
}

#[test]
fn text_is_greater_than_any_number() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "Name".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "5".to_string()).unwrap();
    model.set_user_input(0, 3, 1, "50".to_string()).unwrap();
    model.set_user_input(0, 4, 1, "TRUE".to_string()).unwrap();
    model
        .add_conditional_formatting(0, "A1:A4", cell_is(ValueOperator::GreaterThan, "10", None))
        .unwrap();
    model.evaluate();

    assert!(red_at(&model, 1, 1), "a header is above 10, as in Excel");
    assert!(!red_at(&model, 2, 1));
    assert!(red_at(&model, 3, 1));
    assert!(red_at(&model, 4, 1), "a boolean is above every number");
}

#[test]
fn blanks_count_as_zero_against_a_number() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "10".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "".to_string()).unwrap();
    model
        .add_conditional_formatting(0, "A1:A5", cell_is(ValueOperator::LessThan, "5", None))
        .unwrap();
    model.evaluate();

    assert!(!red_at(&model, 1, 1));
    for row in 2..=5 {
        assert!(red_at(&model, row, 1), "blank row {row} is 0, below 5");
    }
    assert!(!red_at(&model, 6, 1), "outside the range");
    assert!(!red_at(&model, 2, 2), "outside the range");
}

#[test]
fn equal_to_zero_formats_blanks() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "0".to_string()).unwrap();
    model
        .add_conditional_formatting(0, "A1:A2", cell_is(ValueOperator::Equal, "0", None))
        .unwrap();
    model.evaluate();

    assert!(red_at(&model, 1, 1));
    assert!(red_at(&model, 2, 1));
}

#[test]
fn a_blank_is_below_any_text() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "b".to_string()).unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A2",
            cell_is(ValueOperator::GreaterThan, "\"a\"", None),
        )
        .unwrap();
    model.evaluate();

    assert!(red_at(&model, 1, 1));
    assert!(!red_at(&model, 2, 1), "a blank is \"\", not above \"a\"");
}

#[test]
fn text_compares_without_case() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "ABC".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "abd".to_string()).unwrap();
    model
        .add_conditional_formatting(0, "A1:A2", cell_is(ValueOperator::Equal, "\"abc\"", None))
        .unwrap();
    model.evaluate();

    assert!(red_at(&model, 1, 1));
    assert!(!red_at(&model, 2, 1));
}

#[test]
fn errors_match_nothing() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "=1/0".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "#N/A".to_string()).unwrap();
    model
        .add_conditional_formatting(0, "A1:A2", cell_is(ValueOperator::NotEqual, "5", None))
        .unwrap();
    model.evaluate();

    assert!(!red_at(&model, 1, 1));
    assert!(!red_at(&model, 2, 1));
}

#[test]
fn an_error_bound_matches_nothing() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A9", cell_is(ValueOperator::LessThan, "=1/0", None))
        .unwrap();
    model.evaluate();

    for row in 1..=9 {
        assert!(!red_at(&model, row, 1));
    }
}

#[test]
fn between_takes_its_bounds_in_either_order() {
    let mut model = model_with_cores();
    model
        .add_conditional_formatting(0, "A1:A7", cell_is(ValueOperator::Between, "16", Some("4")))
        .unwrap();
    model.evaluate();

    for row in [3, 4, 5] {
        assert!(is_red(&model, row), "row {row} is between 4 and 16");
    }
    for row in [1, 2, 6, 7] {
        assert!(!is_red(&model, row));
    }
}

#[test]
fn a_bound_on_an_empty_cell_is_zero() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "-1".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "1".to_string()).unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A2",
            cell_is(ValueOperator::GreaterThan, "=$C$1", None),
        )
        .unwrap();
    model.evaluate();

    assert!(!red_at(&model, 1, 1));
    assert!(red_at(&model, 2, 1));
}

#[test]
fn blanks_of_whole_columns_are_kept_once_for_the_rule() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "10".to_string()).unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A1048576",
            cell_is(ValueOperator::LessThan, "5", None),
        )
        .unwrap();
    model.evaluate();

    assert!(!red_at(&model, 1, 1));
    assert!(red_at(&model, 2, 1));
    assert!(red_at(&model, 1_048_576, 1));
    assert!(model.cf_results(0, 1, 1).is_empty());

    // A value typed into a blank takes its own result.
    model.set_user_input(0, 7, 1, "6".to_string()).unwrap();
    model.evaluate();
    assert!(!red_at(&model, 7, 1));
    assert!(red_at(&model, 8, 1));
}

#[test]
fn a_rule_over_many_areas_formats_no_blank() {
    let mut model = new_empty_model();
    let areas: Vec<String> = (1..=65).map(|row| format!("A{row}")).collect();
    model
        .add_conditional_formatting(
            0,
            &areas.join(" "),
            cell_is(ValueOperator::LessThan, "5", None),
        )
        .unwrap();
    model.set_user_input(0, 1, 1, "1".to_string()).unwrap();
    model.evaluate();

    assert!(red_at(&model, 1, 1));
    assert!(!red_at(&model, 2, 1));
}

#[test]
fn a_bound_that_is_a_one_cell_reference_compares_as_its_cell() {
    let mut model = model_with_cores();
    model.set_user_input(0, 1, 3, "8".to_string()).unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A7",
            cell_is(ValueOperator::GreaterThan, "=OFFSET($C$1,0,0)", None),
        )
        .unwrap();
    model.evaluate();

    for row in [5, 6, 7] {
        assert!(
            is_red(&model, row),
            "row {row} should match GreaterThan OFFSET($C$1) = 8"
        );
    }
    for row in [1, 2, 3, 4] {
        assert!(
            !is_red(&model, row),
            "row {row} should not match GreaterThan OFFSET($C$1) = 8"
        );
    }
}

// What C1 and Sheet2!C1 hold, and the rows Excel formats as greater and as less than them. Row 8
// is blank.
type OneCellCase = (&'static str, &'static [i32], &'static [i32]);

const ONE_CELL_CASES: [OneCellCase; 6] = [
    ("5", &[4, 5, 6, 7], &[1, 2, 3, 8]),
    ("0", &[1, 2, 3, 4, 5, 6, 7], &[]),
    ("", &[1, 2, 3, 4, 5, 6, 7], &[]),
    ("abc", &[], &[1, 2, 3, 4, 5, 6, 7, 8]),
    ("FALSE", &[], &[1, 2, 3, 4, 5, 6, 7]),
    ("TRUE", &[], &[1, 2, 3, 4, 5, 6, 7, 8]),
];

fn red_rows(model: &crate::Model<'static>) -> Vec<i32> {
    (1..=8).filter(|&row| is_red(model, row)).collect()
}

#[test]
fn a_one_cell_reference_bound_formats_what_excel_does_for_any_value_of_its_cell() {
    for bound in super::ONE_CELL_REFERENCES {
        for (value, greater, less) in ONE_CELL_CASES {
            for (operator, expected) in [
                (ValueOperator::GreaterThan, greater),
                (ValueOperator::LessThan, less),
            ] {
                let mut model = model_with_cores();
                model.new_sheet();
                for sheet in [0, 1] {
                    model
                        .set_user_input(sheet, 1, 3, value.to_string())
                        .unwrap();
                }
                model
                    .add_conditional_formatting(0, "A1:A8", cell_is(operator, bound, None))
                    .unwrap();
                model.evaluate();
                assert_eq!(red_rows(&model), expected, "{bound}, C1 = {value:?}");
            }
        }
    }
}

#[test]
fn between_takes_two_one_cell_references_in_either_order() {
    for (first, second) in [
        ("=OFFSET($C$1,0,0)", "=OFFSET($C$1,1,0)"),
        ("=INDIRECT(\"C2\")", "=INDIRECT(\"C1\")"),
    ] {
        let mut model = model_with_cores();
        model.set_user_input(0, 1, 3, "4".to_string()).unwrap();
        model.set_user_input(0, 2, 3, "16".to_string()).unwrap();
        let rule = cell_is(ValueOperator::Between, first, Some(second));
        model.add_conditional_formatting(0, "A1:A8", rule).unwrap();
        model.evaluate();
        assert_eq!(red_rows(&model), [3, 4, 5], "{first}, {second}");
    }
}

#[test]
fn editing_the_cell_of_a_one_cell_reference_bound_formats_again() {
    for bound in super::ONE_CELL_REFERENCES {
        let mut model = model_with_cores();
        model.new_sheet();
        let rule = cell_is(ValueOperator::GreaterThan, bound, None);
        model.add_conditional_formatting(0, "A1:A8", rule).unwrap();
        model.evaluate_indexed();
        assert_eq!(red_rows(&model), [1, 2, 3, 4, 5, 6, 7], "{bound}");

        for (value, expected) in [
            ("8", &[5, 6, 7][..]),
            ("32", &[7]),
            ("", &[1, 2, 3, 4, 5, 6, 7]),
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
            assert_eq!(red_rows(&model), expected, "{bound}, C1 = {value:?}");
        }
    }
}

#[test]
fn a_cell_kept_only_for_its_style_is_a_blank_after_an_incremental_update() {
    let mut model = new_empty_model();
    model
        .add_conditional_formatting(0, "A1:A3", cell_is(ValueOperator::LessThan, "5", None))
        .unwrap();
    model.evaluate_indexed();
    assert!(red_at(&model, 2, 1));

    // A style change, such as the one a cut leaves at its source, is no edited cell.
    model
        .workbook
        .worksheet_mut(0)
        .unwrap()
        .set_cell_style(2, 1, 0)
        .unwrap();
    model.evaluate_incremental(&edits_of(&[]));
    assert_eq!(
        model.last_recalculation(),
        crate::Recalculation::Incremental
    );
    assert!(red_at(&model, 2, 1));

    model.evaluate_indexed();
    assert!(red_at(&model, 2, 1));
}
