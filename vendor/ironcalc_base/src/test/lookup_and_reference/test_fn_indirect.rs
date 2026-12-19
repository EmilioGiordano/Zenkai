#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn test_indirect_a1_style_omitted() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"B2\")");
    model._set("B2", "100");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "100");
}

#[test]
fn test_indirect_a1_style_with_true() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"B2\", TRUE)");
    model._set("B2", "200");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "200");
}

#[test]
fn test_indirect_second_arg_coercion_and_errors() {
    let mut model = new_empty_model();
    model._set("B2", "42");
    model._set("A1", "=INDIRECT(\"R2C2\", 0)");
    model._set("A2", "=INDIRECT(\"B2\", 1)");
    model._set("A3", "=INDIRECT(\"B2\", \"bad\")");
    model._set("A4", "=INDIRECT(\"B2\", 1/0)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "42");
    assert_eq!(model._get_text("A2"), "42");
    assert_eq!(model._get_text("A3"), "#VALUE!");
    assert_eq!(model._get_text("A4"), "#DIV/0!");
}

#[test]
fn test_indirect_r1c1_absolute() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"R2C2\", FALSE)");
    model._set("A2", "=INDIRECT(\"r2c2\", FALSE)");
    model._set("B2", "400");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "400");
    assert_eq!(model._get_text("A2"), "400");
}

#[test]
fn test_indirect_r1c1_relative_offsets_and_omitted() {
    let mut model = new_empty_model();
    model._set("A1", "11");
    model._set("A3", "31");
    model._set("C3", "33");
    model._set("D2", "24");
    model._set("E2", "25");

    // Relative positive and negative offsets from B2 (row 2, col 2)
    model._set("B2", "=INDIRECT(\"R[1]C[1]\", FALSE)");
    model._set("B3", "=INDIRECT(\"R[-2]C[-1]\", FALSE)");
    model._set("B4", "=INDIRECT(\"R[-1]C[-1]\", FALSE)");
    // Omitted row or column offset (R2C uses formula's column; RC4 uses formula's row)
    model._set("D5", "=INDIRECT(\"R2C\", FALSE)");
    model._set("B5", "=INDIRECT(\"RC[-1]\", FALSE)");
    model._set("A5", "51");
    model._set("C2", "=INDIRECT(\"RC5\", FALSE)");
    // Pure RC resolves to the formula's own cell coordinates
    model._set(
        "F7",
        "=ROW(INDIRECT(\"RC\", FALSE))*100+COLUMN(INDIRECT(\"RC\", FALSE))",
    );

    model.evaluate();
    assert_eq!(model._get_text("B2"), "33");
    assert_eq!(model._get_text("B3"), "11");
    assert_eq!(model._get_text("B4"), "31");
    assert_eq!(model._get_text("D5"), "24");
    assert_eq!(model._get_text("B5"), "51");
    assert_eq!(model._get_text("C2"), "25");
    assert_eq!(model._get_text("F7"), "706");
}

#[test]
fn test_indirect_r1c1_invalid_and_out_of_sheet_returns_ref() {
    let mut model = new_empty_model();
    model._set("A1", "=INDIRECT(\"INVALID\", FALSE)");
    model._set("A2", "=INDIRECT(\"R[-2]C1\", FALSE)");
    model._set("A3", "=INDIRECT(\"R1C[-1]\", FALSE)");
    model._set("A4", "=INDIRECT(\"R0C1\", FALSE)");
    model._set("A5", "=INDIRECT(\"R1048577C1\", FALSE)");
    model._set("A6", "=INDIRECT(\"R1C16385\", FALSE)");
    model._set("A7", "=INDIRECT(\"R[]C1\", FALSE)");
    model._set("A8", "=INDIRECT(\"R-1C1\", FALSE)");
    model.evaluate();
    for cell in ["A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8"] {
        assert_eq!(model._get_text(cell), "#REF!", "cell {cell}");
    }
}

#[test]
fn test_indirect_r1c1_range_and_whole_row_col() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");
    model._set("B1", "4");
    model._set("B2", "5");
    model._set("B3", "6");
    model._set("C1", "7");
    model._set("C2", "8");
    model._set("C3", "9");

    model._set("D1", "=SUM(INDIRECT(\"R1C1:R3C3\", FALSE))");
    model._set("D3", "=SUM(INDIRECT(\"R[-2]C[-3]:R[0]C[-1]\", FALSE))");
    model._set("D4", "=SUM(INDIRECT(\"R2\", FALSE))");
    model._set("D5", "=SUM(INDIRECT(\"C2\", FALSE))");
    model.evaluate();

    assert_eq!(model._get_text("D1"), "45");
    assert_eq!(model._get_text("D3"), "45");
    assert_eq!(model._get_text("D4"), "15");
    assert_eq!(model._get_text("D5"), "15");
}

#[test]
fn test_indirect_r1c1_cross_sheet() {
    let mut model = new_empty_model();
    let (_, second_sheet) = model.new_sheet();
    let (third_name, third_sheet) = model.new_sheet();
    model.rename_sheet(&third_name, "My sheet").unwrap();

    model
        .set_user_input(second_sheet, 1, 1, "77".to_string())
        .unwrap();
    model
        .set_user_input(third_sheet, 2, 3, "88".to_string())
        .unwrap();
    model
        .set_user_input(second_sheet, 2, 1, "10".to_string())
        .unwrap();
    model
        .set_user_input(second_sheet, 2, 2, "20".to_string())
        .unwrap();

    model._set("A1", "=INDIRECT(\"Sheet2!R1C1\", FALSE)");
    model._set("A2", "=INDIRECT(\"'My sheet'!R2C3\", FALSE)");
    model._set("A3", "=SUM(INDIRECT(\"Sheet2!R2C1:R2C2\", FALSE))");
    model._set("A4", "=INDIRECT(\"NoSuchSheet!R1C1\", FALSE)");
    model.evaluate();

    assert_eq!(model._get_text("A1"), "77");
    assert_eq!(model._get_text("A2"), "88");
    assert_eq!(model._get_text("A3"), "30");
    assert_eq!(model._get_text("A4"), "#REF!");
}
