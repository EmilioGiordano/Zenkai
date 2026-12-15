#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::types::{Alignment, HorizontalAlignment};
use crate::Model;

fn setup_model_with_prefix(row: i32, text: &str, halign: HorizontalAlignment) -> Model<'_> {
    let mut model = new_empty_model();
    model.set_user_input(0, row, 1, text.to_string()).unwrap();
    let style_base = model.get_style_for_cell(0, row, 1).unwrap();
    let mut style = style_base;
    style.alignment = Some(Alignment {
        horizontal: halign,
        ..Default::default()
    });
    model.set_cell_style(0, row, 1, &style).unwrap();
    // Use a different cell for the CELL formula to preserve the original cell value
    model._set(&format!("B{}", row), &format!("=CELL(\"prefix\", A{row})"));
    model.evaluate();
    model
}

#[test]
fn cell_prefix_left_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Left);
    assert_eq!(model._get_text("B1"), *"'");
}

#[test]
fn cell_prefix_right_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Right);
    assert_eq!(model._get_text("B1"), *"\"");
}

#[test]
fn cell_prefix_center_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Center);
    assert_eq!(model._get_text("B1"), *"^");
}

#[test]
fn cell_prefix_fill_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Fill);
    assert_eq!(model._get_text("B1"), *"\\");
}

#[test]
fn cell_prefix_general_with_text() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::General);
    assert_eq!(model._get_text("B1"), *"'");
}

#[test]
fn cell_prefix_general_with_number() {
    let model = setup_model_with_prefix(1, "42", HorizontalAlignment::General);
    assert_eq!(model._get_text("B1"), *"");
}

#[test]
fn cell_prefix_empty_cell() {
    let mut model = new_empty_model();
    model._set("B1", "=CELL(\"prefix\", A1)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"");
}

#[test]
fn cell_prefix_unstyled_text() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "Hello".to_string()).unwrap();
    model._set("B1", "=CELL(\"prefix\", A1)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"'");
}

#[test]
fn cell_prefix_number_with_explicit_alignment() {
    let model_right = setup_model_with_prefix(1, "42", HorizontalAlignment::Right);
    assert_eq!(model_right._get_text("B1"), *"");

    let model_left = setup_model_with_prefix(1, "42", HorizontalAlignment::Left);
    assert_eq!(model_left._get_text("B1"), *"");
}

#[test]
fn cell_prefix_empty_cell_with_explicit_alignment() {
    let mut model = new_empty_model();
    let mut style = model.get_style_for_cell(0, 1, 1).unwrap();
    style.alignment = Some(Alignment {
        horizontal: HorizontalAlignment::Left,
        ..Default::default()
    });
    model.set_cell_style(0, 1, 1, &style).unwrap();
    model._set("B1", "=CELL(\"prefix\", A1)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"");
}

#[test]
fn cell_prefix_other_alignments_with_text() {
    let justify = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Justify);
    assert_eq!(justify._get_text("B1"), *"");

    let distributed = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Distributed);
    assert_eq!(distributed._get_text("B1"), *"");

    let center_cont =
        setup_model_with_prefix(1, "Hello", HorizontalAlignment::CenterContinuous);
    assert_eq!(center_cont._get_text("B1"), *"");
}

#[test]
fn arguments() {
    let mut model = new_empty_model();
    model._set("A1", "=CELL(\"address\",A1)");
    model._set("A2", "=CELL()");

    model._set("A3", "=INFO(\"recalc\")");
    model._set("A4", "=INFO()");

    model._set("A5", "=N(TRUE)");
    model._set("A6", "=N()");
    model._set("A7", "=N(1, 2)");

    model._set("A8", "=SHEETS()");
    model._set("A9", "=SHEETS(1)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"$A$1");
    assert_eq!(model._get_text("A2"), *"#ERROR!");

    assert_eq!(model._get_text("A3"), *"Automatic");
    assert_eq!(model._get_text("A4"), *"#ERROR!");

    assert_eq!(model._get_text("A5"), *"1");
    assert_eq!(model._get_text("A6"), *"#ERROR!");
    assert_eq!(model._get_text("A7"), *"#ERROR!");

    assert_eq!(model._get_text("A8"), *"1");
    assert_eq!(model._get_text("A9"), *"#N/IMPL!");
}

#[test]
fn info_timezone() {
    let mut model = new_empty_model();
    model._set("A1", "=INFO(\"timezone\")");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"UTC");

    model.set_timezone("America/Panama").unwrap();

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"America/Panama");
}

#[test]
fn info_timezones() {
    let mut model = new_empty_model();
    model._set("A1", "=INFO(\"timezones\")");
    model._set("B1", "=COUNTA(A:A)");

    model.evaluate();

    assert_ne!(model._get_text("A1"), *"");
    let timezones = model._get_text("B1").parse::<i32>().unwrap();
    assert!(timezones > 400);
}

#[test]
fn cell_filename() {
    // Default workbook name is model
    let mut model = new_empty_model();

    model._set("A1", "=CELL(\"filename\")");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"[model.xlsx]Sheet1");

    model.workbook.name = "Expenses".to_string();
    model.rename_sheet("Sheet1", "2026").unwrap();

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"[Expenses.xlsx]2026");
}
