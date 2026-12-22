#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Computed by Excel 16.0 build 14334.
const EXCEL_VALUES: &[(&str, &str)] = &[
    ("=ROWS(UNIQUE(C1:C6))", "4"),
    ("=ROWS(SEQUENCE(3,4))", "3"),
    ("=ROWS({1,2,3;4,5,6})", "2"),
    ("=ROWS(C1:D6)", "6"),
    ("=ROWS(C1)", "1"),
    ("=ROWS(5)", "1"),
    ("=ROWS(\"x\")", "1"),
    ("=ROWS(TRUE)", "1"),
    ("=ROWS(1/0)", "#DIV/0!"),
    ("=ROWS(NA())", "#N/A"),
    ("=ROWS(TRANSPOSE(C1:D6))", "2"),
    ("=ROWS(C1:C6*2)", "6"),
    ("=ROWS(SORT(C1:D6))", "6"),
    ("=ROWS(INDEX(C1:D6,0,1))", "6"),
    ("=ROWS(OFFSET(C1,0,0,3,2))", "3"),
    ("=ROWS(INDIRECT(\"C1:C4\"))", "4"),
    ("=ROWS(IF(TRUE,C1:C4))", "4"),
    ("=ROWS(IF({TRUE;FALSE},1,2))", "2"),
    ("=ROWS(CHOOSE(1,C1:C4))", "4"),
    ("=ROWS((C1:C4))", "4"),
    ("=ROWS(C1:C4&\"\")", "4"),
    ("=ROWS(F1)", "1"),
    ("=COLUMNS(UNIQUE(C1:C6))", "1"),
    ("=COLUMNS(SEQUENCE(3,4))", "4"),
    ("=COLUMNS({1,2,3;4,5,6})", "3"),
    ("=COLUMNS(C1:D6)", "2"),
    ("=COLUMNS(C1)", "1"),
    ("=COLUMNS(5)", "1"),
    ("=COLUMNS(1/0)", "#DIV/0!"),
    ("=COLUMNS(NA())", "#N/A"),
    ("=COLUMNS(TRANSPOSE(C1:D6))", "6"),
    ("=COLUMNS(C1:C6*2)", "1"),
    ("=COLUMNS(SORT(C1:D6))", "2"),
    ("=COLUMNS(INDEX(C1:D6,0,1))", "1"),
    ("=COLUMNS(IF(TRUE,C1:C4))", "1"),
    ("=COLUMNS(IF({TRUE;FALSE},1,2))", "1"),
    ("=COLUMNS((C1:C4))", "1"),
    ("=COLUMNS(C1:C4&\"\")", "1"),
    ("=ROWS(-C1:C4)", "4"),
    ("=ROWS(C1:INDEX(C:C,4))", "4"),
    ("=ROWS(INDEX(F1:F2,1))", "1"),
];

#[test]
fn rows_and_columns_measure_references_arrays_and_scalars() {
    let mut model = new_empty_model();
    for (index, value) in ["5", "3", "5", "8", "3", "1"].iter().enumerate() {
        model._set(&format!("C{}", index + 1), value);
        model._set(&format!("D{}", index + 1), &(index + 1).to_string());
    }
    for (index, (formula, _)) in EXCEL_VALUES.iter().enumerate() {
        model._set(&format!("H{}", index + 1), formula);
    }
    model.evaluate();

    let mut mismatches = Vec::new();
    for (index, (formula, expected)) in EXCEL_VALUES.iter().enumerate() {
        let text = model._get_text(&format!("H{}", index + 1));
        if text != *expected {
            mismatches.push(format!("{formula}: {text}, Excel {expected}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

// Evaluating the measured cells would make a formula inside its own argument a cycle.
#[test]
fn a_reference_is_measured_without_evaluating_its_cells() {
    let mut model = new_empty_model();
    model._set("A1", "=ROWS(A:A)");
    model._set("B2", "=COLUMNS(2:2)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"1048576");
    assert_eq!(model._get_text("B2"), *"16384");
}
