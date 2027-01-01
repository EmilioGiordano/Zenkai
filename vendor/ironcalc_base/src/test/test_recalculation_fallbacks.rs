#![allow(clippy::unwrap_used)]

use crate::cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold, ValueOperator};
use crate::types::{Color, Dxf, Fill};
use crate::user_model::recalculation::PendingRecalculation;
use crate::UserModel;

fn color_scale() -> CfRuleInput {
    CfRuleInput::ColorScale {
        thresholds: vec![
            ColorScaleThreshold {
                cfvo: Cfvo::Min,
                color: Color::Rgb("#FF0000".to_string()),
            },
            ColorScaleThreshold {
                cfvo: Cfvo::Max,
                color: Color::Rgb("#00FF00".to_string()),
            },
        ],
    }
}

fn evaluated_model() -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model
        .set_user_input(0, 1, 2, "=SUBTOTAL(109,A1:A5)")
        .unwrap();
    model.new_sheet().unwrap();
    model
        .new_defined_name("total", None, "Sheet1!$A$1")
        .unwrap();
    model
        .add_conditional_formatting(0, "A1:A5", color_scale())
        .unwrap();
    model
        .add_conditional_formatting(0, "B1:B5", color_scale())
        .unwrap();
    model.evaluate();
    model.pause_evaluation();
    model
}

// With evaluation paused, what the change leaves for the next evaluation is observable.
fn recalculates_everything(change: impl FnOnce(&mut UserModel)) -> bool {
    let mut model = evaluated_model();
    change(&mut model);
    matches!(model.pending_recalculation, PendingRecalculation::Workbook)
}

#[test]
fn content_and_presentation_changes_stay_incremental() {
    assert!(!recalculates_everything(|m| m
        .set_user_input(0, 2, 1, "5")
        .unwrap()));
    assert!(!recalculates_everything(|m| m
        .set_columns_width(0, 1, 1, 120.0)
        .unwrap()));
    assert!(!recalculates_everything(|m| m
        .set_rows_height(0, 1, 1, 40.0)
        .unwrap()));
    assert!(!recalculates_everything(|m| m
        .set_frozen_rows_count(0, 1)
        .unwrap()));
}

#[test]
fn inserted_deleted_and_moved_rows_and_columns() {
    assert!(!recalculates_everything(|m| m
        .insert_rows(0, 1, 1)
        .unwrap()));
    assert!(!recalculates_everything(|m| m
        .delete_rows(0, 3, 1)
        .unwrap()));
    assert!(!recalculates_everything(|m| m
        .insert_columns(0, 1, 1)
        .unwrap()));
    assert!(!recalculates_everything(|m| m
        .delete_columns(0, 3, 1)
        .unwrap()));
    // What a spill covers is worked out again.
    assert!(recalculates_everything(|m| {
        m.set_user_input(0, 1, 4, "=SEQUENCE(2)").unwrap();
        m.evaluate();
        m.insert_rows(0, 1, 1).unwrap()
    }));
    assert!(recalculates_everything(|m| m
        .move_rows_action(0, 1, 1, 1)
        .unwrap()));
    assert!(recalculates_everything(|m| m
        .move_columns_action(0, 1, 1, 1)
        .unwrap()));
}

#[test]
fn sheets() {
    assert!(recalculates_everything(|m| m.new_sheet().unwrap()));
    assert!(recalculates_everything(|m| m.duplicate_sheet(0).unwrap()));
    assert!(recalculates_everything(|m| m.delete_sheet(1).unwrap()));
    assert!(recalculates_everything(|m| m
        .rename_sheet(1, "Data")
        .unwrap()));
    assert!(recalculates_everything(|m| m.move_sheet(1, 0).unwrap()));
}

#[test]
fn hiding_and_showing_a_sheet_change_no_value() {
    assert!(!recalculates_everything(|m| m.hide_sheet(1).unwrap()));
    assert!(!recalculates_everything(|m| {
        m.hide_sheet(1).unwrap();
        m.unhide_sheet(1).unwrap();
    }));
    assert!(!recalculates_everything(|m| {
        m.hide_sheet(1).unwrap();
        m.undo().unwrap();
        m.redo().unwrap();
    }));
}

#[test]
fn defined_names() {
    assert!(recalculates_everything(|m| m
        .new_defined_name("other", None, "Sheet1!$A$2")
        .unwrap()));
    assert!(recalculates_everything(|m| m
        .update_defined_name("total", None, "total", None, "Sheet1!$A$3")
        .unwrap()));
    assert!(recalculates_everything(|m| m
        .delete_defined_name("total", None)
        .unwrap()));
}

#[test]
fn array_formulas() {
    assert!(recalculates_everything(|m| m
        .set_user_array_formula(0, 4, 4, 1, 2, "=A1:A2")
        .unwrap()));
}

#[test]
fn locale_and_timezone() {
    assert!(recalculates_everything(|m| m.set_locale("de").unwrap()));
    assert!(recalculates_everything(|m| m
        .set_timezone("Europe/Berlin")
        .unwrap()));
}

// A rule changes no value, so only the rules are evaluated again.
fn evaluates_the_rules_only(change: impl FnOnce(&mut UserModel)) -> bool {
    let mut model = evaluated_model();
    change(&mut model);
    matches!(
        model.pending_recalculation,
        PendingRecalculation::CellsAndRules(_)
    )
}

#[test]
fn conditional_formatting_rules() {
    assert!(evaluates_the_rules_only(|m| m
        .add_conditional_formatting(0, "C1:C5", color_scale())
        .unwrap()));
    assert!(evaluates_the_rules_only(|m| m
        .delete_conditional_formatting(0, 0)
        .unwrap()));
    assert!(evaluates_the_rules_only(|m| m
        .update_conditional_formatting(0, 0, "A1:A9", color_scale())
        .unwrap()));
    assert!(evaluates_the_rules_only(|m| m
        .raise_conditional_formatting_priority(0, 0)
        .unwrap()));
    assert!(evaluates_the_rules_only(|m| {
        m.set_user_input(0, 2, 1, "5").unwrap();
        m.add_conditional_formatting(0, "C1:C5", color_scale())
            .unwrap();
    }));
    assert!(evaluates_the_rules_only(|m| {
        m.add_conditional_formatting(0, "C1:C5", color_scale())
            .unwrap();
        m.insert_rows(0, 1, 1).unwrap();
    }));
    assert!(recalculates_everything(|m| {
        m.add_conditional_formatting(0, "C1:C5", color_scale())
            .unwrap();
        m.delete_sheet(1).unwrap();
    }));
}

#[test]
fn a_rule_change_evaluates_the_rules_without_the_formulas() {
    let mut model = evaluated_model();
    model.resume_evaluation();
    let full = model.get_model().full_evaluations();
    let green = Color::Rgb("#00FF00".to_string());
    let below_five = CfRuleInput::CellIs {
        operator: ValueOperator::LessThan,
        formula: "5".to_string(),
        formula2: None,
        format: Dxf {
            fill: Some(Fill {
                color: green.clone(),
            }),
            ..Dxf::default()
        },
        stop_if_true: false,
    };
    let fill = |model: &UserModel| model.get_extended_cell_style(0, 1, 3).unwrap().style.fill;
    model
        .add_conditional_formatting(0, "C1:C5", below_five)
        .unwrap();
    assert_eq!(model.get_model().full_evaluations(), full);
    assert_eq!(
        model.get_model().last_recalculation(),
        crate::Recalculation::Incremental
    );
    assert_eq!(fill(&model).color, green);

    model.undo().unwrap();
    assert!(fill(&model).color.is_none());
    model.redo().unwrap();
    assert_eq!(fill(&model).color, green);
    assert_eq!(model.get_model().full_evaluations(), full);
}

#[test]
fn rule_changes_in_an_edit_group_evaluate_the_rules_once() {
    let mut model = evaluated_model();
    model.resume_evaluation();
    let passes = |model: &UserModel| model.get_model().conditional_formatting_evaluations();
    let before = passes(&model);
    model.delete_conditional_formatting(0, 1).unwrap();
    assert_eq!(passes(&model), before + 1);

    model.begin_edit_group().unwrap();
    model
        .add_conditional_formatting(0, "C1:C5", color_scale())
        .unwrap();
    model
        .set_conditional_formatting_range(0, 0, "A1:A3")
        .unwrap();
    model.delete_conditional_formatting(0, 1).unwrap();
    assert_eq!(passes(&model), before + 1);
    model.end_edit_group().unwrap();
    assert_eq!(passes(&model), before + 2);

    // Evaluated before it ends, so the step can be committed or abandoned after the work.
    model.begin_edit_group().unwrap();
    model.delete_conditional_formatting(0, 0).unwrap();
    model.evaluate();
    assert_eq!(passes(&model), before + 3);
    model.end_edit_group().unwrap();
    assert_eq!(passes(&model), before + 3);
    assert!(model.can_undo() && !model.can_redo());
}

#[test]
fn abandoning_rule_changes_evaluates_only_what_the_group_evaluated() {
    let mut model = evaluated_model();
    model.resume_evaluation();
    let passes = |model: &UserModel| model.get_model().conditional_formatting_evaluations();
    let styles = |model: &UserModel| {
        format!(
            "{:?} {:?}",
            model.get_extended_cell_style(0, 1, 1).unwrap(),
            model.get_extended_cell_style(0, 1, 3).unwrap()
        )
    };
    let (before, shown) = (passes(&model), styles(&model));

    model.begin_edit_group().unwrap();
    model.delete_conditional_formatting(0, 0).unwrap();
    model
        .add_conditional_formatting(0, "C1:C5", color_scale())
        .unwrap();
    model.abandon_edit_group().unwrap();
    assert_eq!(
        passes(&model),
        before,
        "nothing evaluated, nothing to evaluate back"
    );
    assert!(model.pending_recalculation.is_nothing());
    assert_eq!(styles(&model), shown);

    model.begin_edit_group().unwrap();
    model.delete_conditional_formatting(0, 0).unwrap();
    model.evaluate();
    assert_ne!(styles(&model), shown);
    model.abandon_edit_group().unwrap();
    assert_eq!(passes(&model), before + 2);
    assert_eq!(styles(&model), shown);
}

#[test]
fn abandoning_what_cannot_be_undone_evaluates_what_is_left() {
    let mut model = evaluated_model();
    model.resume_evaluation();
    let passes = |model: &UserModel| model.get_model().conditional_formatting_evaluations();
    let before = passes(&model);

    model.begin_edit_group().unwrap();
    model.delete_conditional_formatting(0, 1).unwrap();
    // Without the rule before it, the deleted one has no place to go back to.
    model.model.workbook.worksheets[0]
        .conditional_formatting
        .clear();
    assert!(model.abandon_edit_group().is_err());
    assert_eq!(passes(&model), before + 1);
    assert!(model.pending_recalculation.is_nothing());
}

#[test]
fn undoing_a_structural_change() {
    let mut model = evaluated_model();
    model.resume_evaluation();
    model.insert_rows(0, 1, 1).unwrap();
    model.pause_evaluation();
    model.undo().unwrap();
    assert!(matches!(
        model.pending_recalculation,
        PendingRecalculation::CellsAndRules(_)
    ));
    model.delete_sheet(1).unwrap();
    model.evaluate();
    model.undo().unwrap();
    assert!(matches!(
        model.pending_recalculation,
        PendingRecalculation::Workbook
    ));
}

#[test]
fn what_needs_no_evaluation_leaves_none_out() {
    let mut model = evaluated_model();
    // Without the dependencies of an indexed evaluation, any other evaluates every formula.
    model.model.evaluate();
    let before = model.get_model().full_evaluations();
    model.set_rows_height(0, 1, 1, 30.0).unwrap();
    model.undo().unwrap();
    model.evaluate_if_left_out();
    assert_eq!(model.get_model().full_evaluations(), before);

    model.begin_edit_group().unwrap();
    model.delete_conditional_formatting(0, 0).unwrap();
    model.abandon_edit_group().unwrap();
    model.evaluate_if_left_out();
    assert_eq!(model.get_model().full_evaluations(), before);
}
