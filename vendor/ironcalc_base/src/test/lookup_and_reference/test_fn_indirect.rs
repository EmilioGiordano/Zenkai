#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn test_indirect_a1_style_no_args() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"B2\")");
    model._set("B2", "100");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "100");
}

#[test]
fn test_indirect_a1_style_with_true() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"B2\", TRUE)");
    model._set("B2", "200");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "200");
}

#[test]
fn test_indirect_a1_style_omitted() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"B2\")");
    model._set("B2", "300");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "300");
}

#[test]
fn test_indirect_r1c1_style() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"R2C2\", FALSE)");
    model._set("B2", "400");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "400");
}

#[test]
fn test_indirect_bad_text() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"INVALID\", FALSE)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#REF!");
}

#[test]
fn test_indirect_range_r1c1() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"R1C1:R3C3\", FALSE)");
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");
    model._set("B1", "4");
    model._set("B2", "5");
    model._set("B3", "6");
    model._set("C1", "7");
    model._set("C2", "8");
    model._set("C3", "9");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "1");
}