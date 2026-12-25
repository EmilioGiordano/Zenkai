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

// A file from Excel leaves out the `@` of a range that is read as one cell; the import puts it.
#[test]
fn fn_type_of_a_range_of_one_cell_is_the_type_of_the_cell() {
    let mut model = new_empty_model();
    model._set("B1", "1");
    model._set("B2", "text");
    model._set("B3", "TRUE");
    model._set("B4", "=1/0");
    model._set("A1", "=TYPE(B1:B1)");
    model._set("A2", "=TYPE(B2:B2)");
    model._set("A3", "=TYPE(B3:B3)");
    model._set("A4", "=TYPE(B4:B4)");
    model._set("A5", "=TYPE(B5:B5)");
    model._set("C2", "=TYPE(@B1:B3)");
    model._set("C3", "=TYPE(B2:B3)");
    model._set("C4", "=TYPE({1})");
    model.evaluate();
    for (cell, expected) in [
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "4"),
        ("A4", "16"),
        ("A5", "1"),
        ("C2", "2"),
        ("C3", "64"),
        ("C4", "64"),
    ] {
        assert_eq!(model._get_text(cell), expected, "{cell}");
    }
}
