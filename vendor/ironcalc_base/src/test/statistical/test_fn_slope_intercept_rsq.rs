use crate::test::util::new_empty_model;

#[test]
fn slope_intercept_rsq_excel_examples() {
    let mut model = new_empty_model();
    // Microsoft Excel SLOPE / RSQ documentation dataset (known_y's in A2:A8, known_x's in B2:B8)
    for (row, (y, x)) in [
        ("2", "6"),
        ("3", "5"),
        ("9", "11"),
        ("1", "7"),
        ("8", "5"),
        ("7", "4"),
        ("5", "4"),
    ]
    .iter()
    .enumerate()
    {
        model._set(&format!("A{}", row + 2), y);
        model._set(&format!("B{}", row + 2), x);
    }

    // Microsoft Excel INTERCEPT documentation uses the first 5 pairs (A2:A6, B2:B6)
    model._set("C1", "=SLOPE(A2:A8, B2:B8)");
    model._set("C2", "=SLOPE(B2:B8, A2:A8)");
    model._set("C3", "=INTERCEPT(A2:A6, B2:B6)");
    model._set("C4", "=RSQ(A2:A8, B2:B8)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"0.305555556");
    assert_eq!(model._get_text("C2"), *"0.189655172");
    assert_eq!(model._get_text("C3"), *"0.048387097");
    assert_eq!(model._get_text("C4"), *"0.057950192");
}

#[test]
fn slope_intercept_rsq_ignore_text_and_booleans_in_ranges() {
    let mut model = new_empty_model();
    for (row, (y, x)) in [
        ("2", "6"),
        ("text", "5"),
        ("3", "5"),
        ("9", "11"),
        ("1", "TRUE"),
        ("1", "7"),
        ("8", "5"),
    ]
    .iter()
    .enumerate()
    {
        model._set(&format!("A{}", row + 2), y);
        model._set(&format!("B{}", row + 2), x);
    }

    model._set("C1", "=SLOPE(A2:A8, B2:B8)");
    model._set("C2", "=INTERCEPT(A2:A8, B2:B8)");
    model._set("C3", "=RSQ(A2:A8, B2:B8)");

    model.evaluate();

    // Matches the 5 numeric pairs (2,6), (3,5), (9,11), (1,7), (8,5)
    assert_eq!(model._get_text("C1"), *"0.669354839");
    assert_eq!(model._get_text("C2"), *"0.048387097");
    assert_eq!(model._get_text("C3"), *"0.208858841");
}

#[test]
fn slope_intercept_rsq_errors_and_wrong_arg_counts() {
    let mut model = new_empty_model();
    model._set("A1", "2");
    model._set("B1", "5");
    model._set("A2", "4");
    model._set("B2", "5");
    model._set("A3", "6");
    model._set("B3", "5");

    model._set("C1", "=SLOPE(E1:E5, F1:F5)");
    model._set("C2", "=INTERCEPT(E1:E5, F1:F5)");
    model._set("C3", "=RSQ(E1:E5, F1:F5)");

    model._set("C4", "=SLOPE(A1:A3, B1:B3)");
    model._set("C5", "=INTERCEPT(A1:A3, B1:B3)");
    model._set("C6", "=RSQ(A1:A3, B1:B3)");

    model._set("C7", "=SLOPE(A1:A1, B1:B1)");
    model._set("C8", "=INTERCEPT(A1:A1, B1:B1)");
    model._set("C9", "=RSQ(A1:A1, B1:B1)");

    model._set("D1", "=SLOPE()");
    model._set("D2", "=SLOPE(A1:A3)");
    model._set("D3", "=SLOPE(A1:A3, B1:B3, A1:A3)");
    model._set("D4", "=INTERCEPT()");
    model._set("D5", "=INTERCEPT(A1:A3)");
    model._set("D6", "=INTERCEPT(A1:A3, B1:B3, A1:A3)");
    model._set("D7", "=RSQ()");
    model._set("D8", "=RSQ(A1:A3)");
    model._set("D9", "=RSQ(A1:A3, B1:B3, A1:A3)");

    model.evaluate();

    for cell in ["C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9"] {
        assert_eq!(model._get_text(cell), *"#DIV/0!", "cell {cell}");
    }
    for cell in ["D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9"] {
        assert_eq!(model._get_text(cell), *"#ERROR!", "cell {cell}");
    }
}
