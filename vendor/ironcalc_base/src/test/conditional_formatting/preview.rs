#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRule, ValueOperator},
    test::util::new_empty_model,
    Model,
};

fn cell_is(operator: ValueOperator, formula: &str) -> CfRule {
    CfRule::CellIs {
        operator,
        formula: formula.to_string(),
        formula2: None,
        dxf_id: 0,
        stop_if_true: false,
    }
}

fn model_with(inputs: &[(i32, &str)]) -> Model<'static> {
    let mut model = new_empty_model();
    for &(row, input) in inputs {
        model.set_user_input(0, row, 1, input.to_string()).unwrap();
    }
    model.evaluate();
    model
}

#[test]
fn matches_are_found_without_storing_the_rule() {
    let inputs: Vec<(i32, String)> = (1..=10).map(|row| (row, row.to_string())).collect();
    let inputs: Vec<(i32, &str)> = inputs.iter().map(|(row, v)| (*row, v.as_str())).collect();
    let mut model = model_with(&inputs);
    let rule = cell_is(ValueOperator::GreaterThan, "5");

    let all = model
        .conditional_formatting_matches(0, "A1:A10", &rule, (1, 1, 20, 5))
        .unwrap();
    assert_eq!(all, vec![(6, 1), (7, 1), (8, 1), (9, 1), (10, 1)]);
    let shown = model
        .conditional_formatting_matches(0, "A1:A10", &rule, (1, 1, 7, 1))
        .unwrap();
    assert_eq!(shown, vec![(6, 1), (7, 1)]);

    assert!(model.get_conditional_formatting_list(0).unwrap().is_empty());
    assert!(model.cf_results(0, 6, 1).is_empty());
}

#[test]
fn blanks_that_match_are_found_where_shown() {
    let mut model = model_with(&[(1, "10"), (2, "10"), (3, "10")]);
    let rule = cell_is(ValueOperator::LessThan, "5");

    let found = model
        .conditional_formatting_matches(0, "A1:A1048576", &rule, (1, 1, 6, 2))
        .unwrap();
    assert_eq!(found, vec![(4, 1), (5, 1), (6, 1)]);
}

#[test]
fn duplicates_are_counted_over_the_whole_range() {
    let mut model = model_with(&[(1, "x"), (2, "y"), (9, "X")]);
    let rule = CfRule::DuplicateValues {
        dxf_id: 0,
        stop_if_true: false,
    };

    let found = model
        .conditional_formatting_matches(0, "A1:A10 C1:C2", &rule, (1, 1, 3, 3))
        .unwrap();
    assert_eq!(found, vec![(1, 1)]);
}

#[test]
fn the_stored_results_are_kept() {
    let mut model = model_with(&[(1, "1")]);
    model
        .add_conditional_formatting(
            0,
            "A1",
            crate::cf_types::CfRuleInput::CellIs {
                operator: ValueOperator::Equal,
                formula: "1".to_string(),
                formula2: None,
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.evaluate();
    let before = format!("{:?}", model.cf_results(0, 1, 1));

    let rule = cell_is(ValueOperator::GreaterThan, "0");
    model
        .conditional_formatting_matches(0, "A1:A3", &rule, (1, 1, 3, 1))
        .unwrap();
    assert_eq!(format!("{:?}", model.cf_results(0, 1, 1)), before);
}

#[test]
fn a_bad_range_or_sheet_is_refused() {
    let mut model = model_with(&[]);
    let rule = cell_is(ValueOperator::GreaterThan, "0");
    assert!(model
        .conditional_formatting_matches(0, "nothing", &rule, (1, 1, 3, 1))
        .is_err());
    assert!(model
        .conditional_formatting_matches(5, "A1", &rule, (1, 1, 3, 1))
        .is_err());
}

#[test]
fn a_typed_formula_is_put_in_the_stored_form() {
    let mut model = model_with(&[]);
    assert_eq!(
        model
            .conditional_formatting_formula_to_internal(0, "=$a$2")
            .unwrap(),
        "=$A$2"
    );
    assert_eq!(
        model
            .conditional_formatting_formula_to_internal(0, "\"abc\"")
            .unwrap(),
        "\"abc\""
    );
    assert!(model
        .conditional_formatting_formula_to_internal(0, "=SUM(")
        .is_err());
}
