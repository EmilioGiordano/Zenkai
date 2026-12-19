use crate::test::util::new_empty_model;

#[test]
fn steyx_excel_example() {
    let mut model = new_empty_model();
    // Microsoft Excel STEYX documentation dataset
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

    model._set("C1", "=STEYX(A2:A8, B2:B8)");
    model._set("C2", "=STEYX(B2:B8, A2:A8)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"3.30571895");
    assert_eq!(model._get_text("C2"), *"2.60437298");
}

#[test]
fn correl_excel_example() {
    let mut model = new_empty_model();
    // Microsoft Excel CORREL documentation dataset
    for (row, (a, b)) in [
        ("3", "9"),
        ("2", "7"),
        ("4", "12"),
        ("5", "15"),
        ("6", "17"),
    ]
    .iter()
    .enumerate()
    {
        model._set(&format!("A{}", row + 2), a);
        model._set(&format!("B{}", row + 2), b);
    }

    model._set("C1", "=CORREL(A2:A6, B2:B6)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"0.997054486");
}

#[test]
fn steyx_and_correl_ignore_text_and_booleans_in_ranges() {
    let mut model = new_empty_model();
    for (row, (a, b)) in [
        ("3", "9"),
        ("text", "99"),
        ("2", "7"),
        ("4", "12"),
        ("TRUE", "1"),
        ("5", "15"),
        ("6", "17"),
    ]
    .iter()
    .enumerate()
    {
        model._set(&format!("A{}", row + 2), a);
        model._set(&format!("B{}", row + 2), b);
    }

    model._set("C1", "=CORREL(A2:A8, B2:B8)");
    model._set("C2", "=STEYX(B2:B8, A2:A8)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"0.997054486");
    assert_eq!(model._get_text("C2"), *"0.365148372");
}

#[test]
fn steyx_and_correl_errors_and_wrong_arg_counts() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("B1", "5");
    model._set("A2", "2");
    model._set("B2", "5");
    model._set("A3", "3");
    model._set("B3", "5");

    model._set("C1", "=STEYX(E1:E5, F1:F5)");
    model._set("C2", "=CORREL(E1:E5, F1:F5)");
    model._set("C3", "=STEYX(A1:A2, B1:B2)");
    model._set("C4", "=CORREL(A1:A1, B1:B1)");
    model._set("C5", "=STEYX(A1:A3, B1:B3)");
    model._set("C6", "=CORREL(A1:A3, B1:B3)");

    model._set("D1", "=STEYX()");
    model._set("D2", "=STEYX(A1:A3)");
    model._set("D3", "=STEYX(A1:A3, B1:B3, A1:A3)");
    model._set("D4", "=CORREL()");
    model._set("D5", "=CORREL(A1:A3)");
    model._set("D6", "=CORREL(A1:A3, B1:B3, A1:A3)");

    model.evaluate();

    for cell in ["C1", "C2", "C3", "C4", "C5", "C6"] {
        assert_eq!(model._get_text(cell), *"#DIV/0!", "cell {cell}");
    }
    for cell in ["D1", "D2", "D3", "D4", "D5", "D6"] {
        assert_eq!(model._get_text(cell), *"#ERROR!", "cell {cell}");
    }
}
