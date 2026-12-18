use crate::test::util::new_empty_model;

#[test]
fn skew_and_skew_p_excel_examples() {
    let mut model = new_empty_model();
    // Microsoft Excel SKEW / SKEW.P documentation asymmetric dataset
    for (row, val) in ["3", "4", "5", "2", "3", "4", "5", "6", "4", "7"]
        .iter()
        .enumerate()
    {
        model._set(&format!("A{}", row + 2), val);
    }
    model._set("A12", "text");
    model._set("A13", "TRUE");

    model._set("B1", "=SKEW(A2:A11)");
    model._set("B2", "=SKEW(A2:A13)");
    model._set("B3", "=SKEW.P(A2:A11)");
    model._set("B4", "=SKEW.P(A2:A13)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"0.359543071");
    assert_eq!(model._get_text("B2"), *"0.359543071");
    assert_eq!(model._get_text("B3"), *"0.303193339");
    assert_eq!(model._get_text("B4"), *"0.303193339");
}

#[test]
fn skew_and_skew_p_errors() {
    let mut model = new_empty_model();
    model._set("A1", "5");
    model._set("A2", "5");
    model._set("A3", "5");
    model._set("A4", "5");

    model._set("B1", "=SKEW()");
    model._set("B2", "=SKEW(1, 2)");
    model._set("B3", "=SKEW(A1:A4)");
    model._set("B4", "=SKEW(C1:C5)");

    model._set("B5", "=SKEW.P()");
    model._set("B6", "=SKEW.P(1)");
    model._set("B7", "=SKEW.P(A1:A4)");
    model._set("B8", "=SKEW.P(C1:C5)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#DIV/0!");
    assert_eq!(model._get_text("B3"), *"#DIV/0!");
    assert_eq!(model._get_text("B4"), *"#DIV/0!");

    assert_eq!(model._get_text("B5"), *"#ERROR!");
    assert_eq!(model._get_text("B6"), *"#DIV/0!");
    assert_eq!(model._get_text("B7"), *"#DIV/0!");
    assert_eq!(model._get_text("B8"), *"#DIV/0!");
}
