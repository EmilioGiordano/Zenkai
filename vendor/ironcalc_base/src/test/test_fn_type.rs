#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn fn_type_array() {
    let mut model = new_empty_model();
    model._set("A1", "=TYPE()");
    model._set("A2", "=TYPE(A1:C30)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#ERROR!");
    assert_eq!(model._get_text("A2"), *"64");
}

#[test]
fn fn_type_of_an_array_is_one_number() {
    let mut model = new_empty_model();
    model._set("A1", "=TYPE({1,2})");
    model._set("A2", "=TYPE(B1:B3*1)");
    model._set("A3", "=TYPE(B1)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"64");
    assert_eq!(model._get_text("A2"), *"64");
    assert_eq!(model._get_text("A3"), *"1");
}
