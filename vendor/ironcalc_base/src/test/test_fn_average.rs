#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn test_fn_average_arguments() {
    let mut model = new_empty_model();
    model._set("A1", "=AVERAGE()");
    model._set("A2", "=AVERAGEA()");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#ERROR!");
    assert_eq!(model._get_text("A2"), *"#ERROR!");
}

#[test]
fn test_fn_average_minimal() {
    let mut model = new_empty_model();
    model._set("B1", "1");
    model._set("B2", "2");
    model._set("B3", "3");
    model._set("B4", "'2");
    // B5 is empty
    model._set("B6", "true");
    model._set("A1", "=AVERAGE(B1:B6)");
    model._set("A2", "=AVERAGEA(B1:B6)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"2");
    assert_eq!(model._get_text("A2"), *"1.4");
}

#[test]
fn test_fn_average_reads_text_as_a_formula_does() {
    let mut model = new_empty_model();
    for (row, (arguments, average)) in (1..).zip([
        ("\"inf\"", "#VALUE!"),
        ("\"nan\"", "#VALUE!"),
        ("\"5%\"", "0.05"),
        ("\"$5\",7", "6"),
    ]) {
        for (column, function) in [("A", "AVERAGE"), ("B", "AVERAGEA")] {
            let cell = format!("{column}{row}");
            let formula = format!("={function}({arguments})");
            model._set(&cell, &formula);
            model.evaluate();
            assert_eq!(model._get_text(&cell), average, "{formula}");
        }
    }
}
