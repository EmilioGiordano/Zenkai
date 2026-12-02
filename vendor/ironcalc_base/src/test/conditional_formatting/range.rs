#![allow(clippy::unwrap_used)]

use crate::{
    cf_types::{CfRule, CfRuleInput, ValueOperator},
    test::util::new_empty_model,
    types::Color,
    UserModel,
};

fn formula_rule(formula: &str) -> CfRuleInput {
    CfRuleInput::Formula {
        formula: formula.to_string(),
        format: super::red_fill(),
        stop_if_true: false,
    }
}

fn stored(model: &crate::Model, index: usize) -> (String, CfRule) {
    let cf = &model.workbook.worksheets[0].conditional_formatting[index];
    (cf.range.clone(), cf.cf_rule.clone())
}

fn red(model: &crate::Model, row: i32) -> bool {
    model
        .get_extended_style_for_cell(0, row, 1)
        .unwrap()
        .style
        .fill
        .color
        == Color::Rgb("#FF0000".to_string())
}

#[test]
fn relative_references_follow_the_top_left_cell() {
    let mut model = new_empty_model();
    for row in 1..=5 {
        model
            .set_user_input(0, row, 2, (row * 2).to_string())
            .unwrap();
    }
    model
        .add_conditional_formatting(0, "A1:A5", formula_rule("=B1>4"))
        .unwrap();
    model.evaluate();
    assert!(!red(&model, 2) && red(&model, 3) && red(&model, 5));

    model
        .set_conditional_formatting_range(0, 0, "A3:A5")
        .unwrap();
    model.evaluate();
    let (range, rule) = stored(&model, 0);
    assert_eq!(range, "A3:A5");
    assert!(matches!(rule, CfRule::Formula { formula, .. } if formula == "=B3>4"));
    assert!(!red(&model, 1) && !red(&model, 2));
    assert!(red(&model, 3) && red(&model, 4) && red(&model, 5));
}

#[test]
fn absolute_references_and_other_kinds_stay() {
    let mut model = new_empty_model();
    model
        .add_conditional_formatting(0, "A1:B5", formula_rule("=$C$1>4"))
        .unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A5",
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "=$D$1".to_string(),
                formula2: None,
                format: super::red_fill(),
                stop_if_true: false,
            },
        )
        .unwrap();
    let (_, formula_before) = stored(&model, 0);
    let (_, cell_is_before) = stored(&model, 1);

    model
        .set_conditional_formatting_range(0, 0, "B2:B5")
        .unwrap();
    model
        .set_conditional_formatting_range(0, 1, "A4:A5")
        .unwrap();
    assert_eq!(stored(&model, 0), ("B2:B5".to_string(), formula_before));
    assert_eq!(stored(&model, 1), ("A4:A5".to_string(), cell_is_before));
}

#[test]
fn a_bad_range_or_index_is_refused() {
    let mut model = new_empty_model();
    model
        .add_conditional_formatting(0, "A1:A5", formula_rule("=B1>4"))
        .unwrap();
    assert!(model.set_conditional_formatting_range(0, 0, "").is_err());
    assert!(model.set_conditional_formatting_range(0, 1, "A1").is_err());
    assert_eq!(stored(&model, 0).0, "A1:A5");
}

#[test]
fn undo_restores_the_range_and_the_formula() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model
        .add_conditional_formatting(0, "A1:A5", formula_rule("=B1>4"))
        .unwrap();
    let before = stored(model.get_model(), 0);

    model
        .set_conditional_formatting_range(0, 0, "A2:A5")
        .unwrap();
    let after = stored(model.get_model(), 0);
    assert_eq!(after.0, "A2:A5");

    model.undo().unwrap();
    assert_eq!(stored(model.get_model(), 0), before);
    model.redo().unwrap();
    assert_eq!(stored(model.get_model(), 0), after);
}
