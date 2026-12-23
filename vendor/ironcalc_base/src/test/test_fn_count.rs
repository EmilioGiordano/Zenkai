#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn test_fn_count_arguments() {
    let mut model = new_empty_model();
    model._set("A1", "=COUNT()");
    model._set("A2", "=COUNTA()");
    model._set("A3", "=COUNTBLANK()");
    model._set("A4", "=COUNTBLANK(C1:D1, H3:H4)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#ERROR!");
    assert_eq!(model._get_text("A2"), *"#ERROR!");
    assert_eq!(model._get_text("A3"), *"#ERROR!");
    assert_eq!(model._get_text("A4"), *"#ERROR!");
}

#[test]
fn test_fn_countif_date_string_criterion() {
    // 45131..=45137 -> 7/24/2023..7/30/2023 (seven dates strictly before 7/31)
    // 45138         -> 7/31/2023
    // 45139, 45200  -> after 7/31/2023
    let mut model = new_empty_model();
    for (idx, serial) in (45131..=45137).enumerate() {
        let cell = format!("B{}", idx + 2);
        model._set(&cell, &serial.to_string());
    }
    model._set("B9", "45138");
    model._set("B10", "45139");
    model._set("B11", "45200");

    model._set("A1", "=COUNTIF(B2:B11, \"<7/31/2023\")");
    model._set("A2", "=COUNTIF(B2:B11, \"<=7/31/2023\")");
    model._set("A3", "=COUNTIF(B2:B11, \"7/31/2023\")");
    model._set("A4", "=COUNTIF(B2:B11, \">7/31/2023\")");
    model._set("A5", "=COUNTIF(B2:B11, \">=7/31/2023\")");
    model._set("A6", "=COUNTIF(B2:B11, \"<>7/31/2023\")");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"7");
    assert_eq!(model._get_text("A2"), *"8");
    assert_eq!(model._get_text("A3"), *"1");
    assert_eq!(model._get_text("A4"), *"2");
    assert_eq!(model._get_text("A5"), *"3");
    assert_eq!(model._get_text("A6"), *"9");
}

#[test]
fn test_fn_count_minimal() {
    let mut model = new_empty_model();
    model._set("B1", "3.1415926");
    model._set("B2", "Tomorrow's the day my bride's gonna come");
    model._set("B3", "'");
    model._set("A1", "=COUNT(B1:B5)");
    model._set("A2", "=COUNTA(B1:B5)");
    model._set("A3", "=COUNTBLANK(B1:B5)");
    model.evaluate();

    // There is only one number
    assert_eq!(model._get_text("A1"), *"1");
    // There are three non-empty cells
    assert_eq!(model._get_text("A2"), *"3");
    // There are 3 blank cells B4, B5 and B3 that contains the empty string
    assert_eq!(model._get_text("A3"), *"3");
}

#[test]
fn test_fn_count_only_counts_the_numbers_of_an_array() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "text");
    model._set("A4", "TRUE");
    model._set("A5", "=1/0");
    for (row, (formula, count)) in (1..).zip([
        ("=COUNT({1,2;3,4})", "4"),
        ("=COUNT({1,\"5\",TRUE,\"x\",#N/A})", "1"),
        ("=COUNT({\"a\",TRUE})", "0"),
        // On their own, a boolean and the text of a number do count.
        ("=COUNT(TRUE,\"5\",\"x\")", "2"),
        ("=COUNT({1,2},3,A1:A5)", "5"),
        // TRUE*1 is a number, "text"*1 and 1/0 are errors, and the empty A6 is 0.
        ("=COUNT(A1:A6*1)", "4"),
        ("=COUNT(A1:A2>1)", "0"),
        ("=COUNT(--(A1:A2>1))", "2"),
        ("=COUNT(IF(A1:A2>1,A1:A2))", "1"),
        ("=COUNT(1/(A1:A2>1))", "1"),
    ]) {
        let cell = format!("C{row}");
        model._set(&cell, formula);
        model.evaluate();
        assert_eq!(model._get_text(&cell), count, "{formula}");
    }
}

#[test]
fn test_fn_count_reads_text_as_a_formula_does() {
    let mut model = new_empty_model();
    for (row, (formula, count)) in (1..).zip([
        ("=COUNT(\"inf\")", "0"),
        ("=COUNT(\"nan\",\"-infinity\")", "0"),
        ("=COUNT(\"5%\")", "1"),
        ("=COUNT(\"$5\",\" 7 \",\"\")", "2"),
    ]) {
        let cell = format!("C{row}");
        model._set(&cell, formula);
        model.evaluate();
        assert_eq!(model._get_text(&cell), count, "{formula}");
    }
}
