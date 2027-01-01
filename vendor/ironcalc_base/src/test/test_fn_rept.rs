#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn simple_cases() {
    let mut model = new_empty_model();
    model._set("A1", "Well");

    model._set("B1", "=REPT(A1, 3)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"WellWellWell");
}

#[test]
fn wrong_number_of_arguments() {
    let mut model = new_empty_model();
    model._set("A1", "Well");

    model._set("B1", "=REPT(A1)");
    model._set("B2", "=REPT(A1,3,1)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
}

#[test]
fn a_length_past_i32_is_an_error_not_an_overflow() {
    let mut model = new_empty_model();
    // 4 characters 2^29 times is 2^31, which wraps an i32 product to a negative length.
    model._set("B1", "=REPT(\"abcd\", 536870912)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#VALUE!");
}

#[test]
fn the_limit_counts_the_characters_of_accented_texts_and_not_their_bytes() {
    let mut model = new_empty_model();
    model._set("B1", "=LEN(REPT(\"é\",20000))");
    model._set("B2", "=LEN(REPT(\"€\",32767))");
    model._set("B3", "=REPT(\"€\",32768)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"20000");
    assert_eq!(model._get_text("B2"), *"32767");
    assert_eq!(model._get_text("B3"), *"#VALUE!");
}
