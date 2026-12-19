use crate::test::util::new_empty_model;

#[test]
fn harmean_excel_example_and_text_in_range() {
    let mut model = new_empty_model();
    // Microsoft Excel HARMEAN documentation dataset
    for (row, val) in ["4", "5", "8", "7", "11", "4", "3"].iter().enumerate() {
        model._set(&format!("A{}", row + 2), val);
    }
    model._set("A9", "text");
    model._set("A10", "TRUE");

    model._set("B1", "=HARMEAN(A2:A8)");
    model._set("B2", "=HARMEAN(A2:A10)");
    model._set("B3", "=HARMEAN(1, 2, 3, 4)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"5.028375962");
    assert_eq!(model._get_text("B2"), *"5.028375962");
    assert_eq!(model._get_text("B3"), *"1.92");
}

#[test]
fn harmean_errors() {
    let mut model = new_empty_model();
    model._set("B1", "=HARMEAN()");
    model._set("B2", "=HARMEAN(-1, 2, 3)");
    model._set("B3", "=HARMEAN(0, 2, 3)");
    model._set("B4", "=HARMEAN(A1:A5)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#NUM!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    // IronCalc currently returns #DIV/0! on an empty range (Excel returns #NUM!)
    assert_eq!(model._get_text("B4"), *"#DIV/0!");
}

#[test]
fn kurt_excel_example_and_text_in_range() {
    let mut model = new_empty_model();
    // Microsoft Excel KURT documentation dataset
    for (row, val) in ["3", "4", "5", "2", "3", "4", "5", "6", "4", "7"]
        .iter()
        .enumerate()
    {
        model._set(&format!("A{}", row + 2), val);
    }
    model._set("A12", "text");
    model._set("A13", "FALSE");

    model._set("B1", "=KURT(A2:A11)");
    model._set("B2", "=KURT(A2:A13)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"-0.151799637");
    assert_eq!(model._get_text("B2"), *"-0.151799637");
}

#[test]
fn kurt_errors() {
    let mut model = new_empty_model();
    model._set("A1", "5");
    model._set("A2", "5");
    model._set("A3", "5");
    model._set("A4", "5");

    model._set("B1", "=KURT()");
    model._set("B2", "=KURT(1, 2, 3)");
    model._set("B3", "=KURT(A1:A4)");
    model._set("B4", "=KURT(C1:C5)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#DIV/0!");
    assert_eq!(model._get_text("B3"), *"#DIV/0!");
    assert_eq!(model._get_text("B4"), *"#DIV/0!");
}
