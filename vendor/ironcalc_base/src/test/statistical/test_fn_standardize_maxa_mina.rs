use crate::test::util::new_empty_model;

#[test]
fn standardize_excel_example_and_errors() {
    let mut model = new_empty_model();
    // Microsoft Excel STANDARDIZE documentation example
    model._set("A1", "42");
    model._set("A2", "40");
    model._set("A3", "1.5");

    model._set("B1", "=STANDARDIZE(A1, A2, A3)");
    model._set("B2", "=STANDARDIZE(5, 3, 2)");
    model._set("B3", "=STANDARDIZE(5, 3, 0)");
    model._set("B4", "=STANDARDIZE(5, 3, -1.5)");
    model._set("B5", "=STANDARDIZE()");
    model._set("B6", "=STANDARDIZE(5)");
    model._set("B7", "=STANDARDIZE(5, 3)");
    model._set("B8", "=STANDARDIZE(5, 3, 2, 1)");
    model._set("B9", "=STANDARDIZE(D1, D2, D3)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"1.333333333");
    assert_eq!(model._get_text("B2"), *"1");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
    assert_eq!(model._get_text("B5"), *"#ERROR!");
    assert_eq!(model._get_text("B6"), *"#ERROR!");
    assert_eq!(model._get_text("B7"), *"#ERROR!");
    assert_eq!(model._get_text("B8"), *"#ERROR!");
    assert_eq!(model._get_text("B9"), *"#NUM!");
}

#[test]
fn maxa_excel_examples_text_and_empty_range() {
    let mut model = new_empty_model();
    // Microsoft Excel MAXA documentation dataset: TRUE evaluates as 1 (> 0.5)
    model._set("A2", "0");
    model._set("A3", "0.2");
    model._set("A4", "0.5");
    model._set("A5", "0.4");
    model._set("A6", "TRUE");

    // Text in a referenced cell range evaluates as 0 (> negative numbers)
    model._set("B2", "-5");
    model._set("B3", "-2");
    model._set("B4", "text");

    model._set("C1", "=MAXA(A2:A6)");
    model._set("C2", "=MAXA(A2:A5)");
    model._set("C3", "=MAXA(B2:B4)");
    model._set("C4", "=MAXA(E1:E5)");
    model._set("C5", "=MAXA()");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"1");
    assert_eq!(model._get_text("C2"), *"0.5");
    assert_eq!(model._get_text("C3"), *"0");
    // IronCalc currently returns #VALUE! on an empty range (Excel returns 0)
    assert_eq!(model._get_text("C4"), *"#VALUE!");
    assert_eq!(model._get_text("C5"), *"#ERROR!");
}

#[test]
fn mina_excel_examples_text_and_empty_range() {
    let mut model = new_empty_model();
    // TRUE evaluates as 1 (< 2); FALSE and text in a range evaluate as 0 (< 2)
    model._set("A2", "TRUE");
    model._set("A3", "2");
    model._set("A4", "5");

    model._set("B2", "2");
    model._set("B3", "5");
    model._set("B4", "text");

    model._set("C2", "FALSE");
    model._set("C3", "2");
    model._set("C4", "5");

    model._set("D1", "=MINA(A2:A4)");
    model._set("D2", "=MINA(B2:B4)");
    model._set("D3", "=MINA(C2:C4)");
    model._set("D4", "=MINA(E1:E5)");
    model._set("D5", "=MINA()");

    model.evaluate();

    assert_eq!(model._get_text("D1"), *"1");
    assert_eq!(model._get_text("D2"), *"0");
    assert_eq!(model._get_text("D3"), *"0");
    // IronCalc currently returns #VALUE! on an empty range (Excel returns 0)
    assert_eq!(model._get_text("D4"), *"#VALUE!");
    assert_eq!(model._get_text("D5"), *"#ERROR!");
}
