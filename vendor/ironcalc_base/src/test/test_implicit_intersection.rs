#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn simple_colum() {
    let mut model = new_empty_model();
    // We populate cells A1 to A3
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");

    model._set("C2", "=@A1:A3");

    model.evaluate();

    assert_eq!(model._get_text("C2"), "2".to_string());
}

#[test]
fn return_of_array_spills() {
    let mut model = new_empty_model();
    // We populate cells A1 to A3
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");

    // With dynamic arrays, =A1:A3 spills downward from C2
    model._set("C2", "=A1:A3");
    model._set("D2", "=SUM(SIN(A:A)");

    model.evaluate();

    assert_eq!(model._get_text("C2"), "1".to_string());
    assert_eq!(model._get_text("C3"), "2".to_string());
    assert_eq!(model._get_text("C4"), "3".to_string());
    assert_eq!(model._get_text("D2"), "1.89188842".to_string());
}

#[test]
fn concat() {
    let mut model = new_empty_model();
    model._set("A1", "=CONCAT(@B1:B3)");
    model._set("A2", "=CONCAT(B1:B3)");
    model._set("B1", "Hello");
    model._set("B2", " ");
    model._set("B3", "world!");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"Hello");
    assert_eq!(model._get_text("A2"), *"Hello world!");
}

#[test]
fn scalar_context_unwraps_1x1_array_from_offset() {
    // When a non-array formula produces a 1x1 array (e.g. via OFFSET), the
    // unwrapped scalar must be the value stored in the cell.
    let mut model = new_empty_model();
    model._set("B1", "10");
    model._set("B2", "20");
    model._set("B3", "30");

    model._set("A1", "=2 * IF(TRUE, OFFSET(B1, 2, 0), 0)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), "60".to_string());
}

#[test]
fn scalar_context_unwraps_1x1_array_from_offset_for_dependents() {
    // When a non-array formula produces a 1x1 array (e.g. via OFFSET), the
    // unwrapped scalar must be visible to dependents that are evaluated in the
    // same recalculation pass via `ReferenceKind -> evaluate_cell(...)`.
    let mut model = new_empty_model();
    model._set("B1", "10");
    model._set("B2", "20");
    model._set("B3", "30");

    model._set("A1", "=IF(TRUE, OFFSET(B1, 2, 0), 0)");
    model._set("C1", "=A1 + 1");
    model._set("D1", "=A1");

    model.evaluate();

    assert_eq!(model._get_text("A1"), "30".to_string());
    assert_eq!(model._get_text("C1"), "31".to_string());
    assert_eq!(model._get_text("D1"), "30".to_string());
}

#[test]
fn cell_on_another_sheet() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("Sheet2!B2", "42");

    model._set("A1", "=@INDIRECT(\"Sheet2!B2\")");
    model._set("A2", "=@INDIRECT(\"Sheet2!R2C2\",FALSE)");
    model._set("A3", "=@INDIRECT(\"Sheet2!B2\")+0");
    model._set("A4", "=@Sheet2!B2");
    model._set("A5", "=SUM(INDIRECT(\"Sheet2!B1:B5\"))");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"42");
    assert_eq!(model._get_text("A2"), *"42");
    assert_eq!(model._get_text("A3"), *"42");
    assert_eq!(model._get_text("A4"), *"42");
    assert_eq!(model._get_text("A5"), *"42");
}

#[test]
fn range_on_another_sheet() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("E2", "5");
    model._set("Sheet2!A1", "1");
    model._set("Sheet2!A2", "2");
    model._set("Sheet2!A3", "3");
    model._set("Sheet2!B5", "20");
    model._set("Sheet2!C5", "30");
    model._set("Sheet2!D5", "40");
    // The formula cell's row and column pick the cell, as on its own sheet
    model._set("C2", "=@Sheet2!A1:A3");
    model._set("C3", "=@INDIRECT(\"Sheet2!A1:A3\")+0");
    model._set("C1", "=@Sheet2!B5:D5");
    model._set("D7", "=@OFFSET(Sheet2!A5,0,1,1,3)");
    model._set("C9", "=@Sheet2!A1:A3");
    model._set("F9", "=@Sheet2!B5:D5");
    model._set("Sheet2!D2", "=@Sheet1!E1:E3");

    model.evaluate();

    assert_eq!(model._get_text("C2"), *"2");
    assert_eq!(model._get_text("C3"), *"3");
    assert_eq!(model._get_text("C1"), *"30");
    assert_eq!(model._get_text("D7"), *"40");
    assert_eq!(model._get_text("C9"), *"#VALUE!");
    assert_eq!(model._get_text("F9"), *"#VALUE!");
    assert_eq!(model._get_text("Sheet2!D2"), *"5");
}

#[test]
fn range_on_the_same_sheet() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("A3", "3");
    model._set("B5", "20");
    model._set("C5", "30");
    model._set("E1", "7");
    model._set("Sheet2!A2", "200");

    model._set("C2", "=@A1:A3");
    model._set("C1", "=@B5:C5");
    model._set("C9", "=@A1:A3");
    model._set("D3", "=@A1:B3");
    model._set("G9", "=@INDIRECT(\"E1\")");
    model._set("Sheet2!C2", "=@A1:A3");

    model.evaluate();

    assert_eq!(model._get_text("C2"), *"2");
    assert_eq!(model._get_text("C1"), *"30");
    assert_eq!(model._get_text("C9"), *"#VALUE!");
    assert_eq!(model._get_text("D3"), *"#VALUE!");
    assert_eq!(model._get_text("G9"), *"7");
    assert_eq!(model._get_text("Sheet2!C2"), *"200");
}

#[test]
fn an_array_gives_its_top_left_value() {
    let mut model = new_empty_model();
    model._set("A1", "3");
    model._set("A2", "-2");
    model._set("B1", "5");
    model._set("B2", "7");
    // Away from the rows and columns of the arrays, whose position does not count.
    model._set("D9", "=@SEQUENCE(3,2,4)");
    model._set("D10", "=@SEQUENCE(3)+1");
    model._set("D11", "=SUM(@TRANSPOSE(A1:B2))");
    model._set("D12", "=@MMULT(A1:B2,A1:B2)");
    model._set("D13", "=@INDEX(0-A1:A2,0)");
    model._set("D14", "=D9+1");

    model.evaluate();

    assert_eq!(model._get_text("D9"), *"4");
    assert_eq!(model._get_text("E9"), *"");
    assert_eq!(model._get_text("D10"), *"2");
    assert_eq!(model._get_text("D11"), *"3");
    assert_eq!(model._get_text("D12"), *"-1");
    assert_eq!(model._get_text("D13"), *"-3");
    assert_eq!(model._get_text("D14"), *"5");
}
