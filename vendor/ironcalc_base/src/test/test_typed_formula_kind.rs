#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Excel saves each of these as a plain formula: it gives a single value.
#[test]
fn formulas_that_give_one_value_are_plain_formulas() {
    let mut model = new_empty_model();
    model._set("C1", "1");
    model._set("C2", "7");
    model._set("C3", "x");
    model._set("D2", "8");
    let cases = [
        ("A1", "=INDIRECT(\"C2\")", "7"),
        ("A2", "=INDIRECT(\"$C$2\",TRUE)", "7"),
        ("A3", "=INDIRECT(\"C2\")+1", "8"),
        ("A4", "=CHOOSE(2,C1,INDIRECT(\"C2\"))", "7"),
        ("A5", "=CELL(\"type\",C2)", "v"),
        ("A6", "=CELL(\"address\",C1:C3)", "$C$1"),
        ("A7", "=INFO(\"recalc\")", "Automatic"),
        ("A8", "=INDEX(C1:C3,2)", "7"),
        ("A9", "=INDEX(C1:D3,2,2)", "8"),
        ("A10", "=INDEX(C1:C3,MATCH(\"x\",C1:C3,0))", "x"),
        ("A11", "=INDEX({1,2,3},2)", "2"),
        ("A12", "=INDEX(C1:D1,2)", "0"),
        ("A13", "=OFFSET(C1,1,0)", "7"),
        ("A14", "=ADDRESS(2,3)", "$C$2"),
    ];
    for (cell, formula, _) in cases {
        model._set(cell, formula);
    }
    model.evaluate();
    for (cell, formula, value) in cases {
        assert!(
            model._get_cell(cell).dynamic_range().is_none(),
            "{cell}: {formula}"
        );
        assert_eq!(model._get_text(cell), value, "{cell}: {formula}");
    }
}

#[test]
fn formulas_that_may_spill_stay_dynamic_arrays() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("Sheet2!A1", "5");
    model._set("B1", "C2");
    model._set("B2", "2");
    model._set("C1", "1");
    model._set("C2", "7");
    model._set("C3", "x");
    let cases = [
        ("F1", "=SEQUENCE(1)", "1"),
        ("G1", "=INDIRECT(\"C1:C2\")", "1"),
        ("H1", "=INDIRECT(B1)", "7"),
        ("I1", "=INDIRECT(\"R2C3\",FALSE)", "7"),
        ("J1", "=INDIRECT(\"Sheet2!A1\")", "5"),
        ("K1", "=INDEX(C1:D3,2)", "7"),
        ("M1", "=INDEX(C1:C3,0)", "1"),
        ("N1", "=INDEX(C1:C3,B2)", "7"),
    ];
    for (cell, formula, _) in cases {
        model._set(cell, formula);
    }
    model.evaluate();
    for (cell, formula, value) in cases {
        assert!(
            model._get_cell(cell).dynamic_range().is_some(),
            "{cell}: {formula}"
        );
        assert_eq!(model._get_text(cell), value, "{cell}: {formula}");
    }
    assert_eq!(model._get_text("G2"), "7");
    assert_eq!(model._get_text("M3"), "x");
}

#[test]
fn a_choice_that_may_give_a_range_spills() {
    let mut model = new_empty_model();
    for (cell, value) in [("A1", "7"), ("A2", "abcd"), ("A3", "9")] {
        model._set(cell, value);
    }
    model._set("C1", "=ISNUMBER(IFS(TRUE,A1:A3))");
    model._set("D1", "=LEN(SWITCH(1,1,A1:A3))");
    model._set("E1", "=LEN(SWITCH(1,1,A2,A3))");
    model.evaluate();
    let column =
        |column: &str| ["1", "2", "3"].map(|row| model._get_text(&format!("{column}{row}")));
    assert_eq!(column("C"), ["TRUE", "FALSE", "TRUE"]);
    assert_eq!(column("D"), ["1", "4", "1"]);
    assert_eq!(model._get_text("E1"), "4");
    assert!(model._get_cell("E1").dynamic_range().is_none());
}

// `$A$1:$A3` typed in row 3 is one cell as its offsets are stored, and three as it is read.
#[test]
fn a_range_with_one_moving_end_spills() {
    let mut model = new_empty_model();
    for (cell, value) in [("A1", "-1"), ("A2", "-2"), ("A3", "-3"), ("B1", "-9")] {
        model._set(cell, value);
    }
    model._set("C3", "=ABS($A$1:$A3)");
    model._set("E7", "=ABS($A1:B1)");
    model.evaluate();
    for (first, last, values) in [("C3", "C5", ["1", "3"]), ("E7", "F7", ["1", "9"])] {
        assert!(model._get_cell(first).dynamic_range().is_some(), "{first}");
        assert_eq!([model._get_text(first), model._get_text(last)], values);
    }
}

#[test]
fn a_function_of_a_name_of_one_cell_is_a_plain_formula() {
    let mut model = new_empty_model();
    model._set("A1", "-5");
    model._set("A2", "text");
    model.new_defined_name("Rate", None, "Sheet1!$A$1").unwrap();
    model
        .new_defined_name("Rates", None, "Sheet1!$A$1:$A$2")
        .unwrap();
    model._set("C1", "=ABS(Rate)");
    model._set("D1", "=ISNUMBER(Rate)");
    model._set("E1", "=ISNUMBER(Rates)");
    model._set("F1", "=ISNUMBER(SEARCH(Rate,A1))");
    model._set("F2", "=ISNUMBER(SEARCH(Rate,A2))");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "5");
    assert_eq!(model._get_text("D1"), "TRUE");
    assert_eq!(model._get_text("E2"), "FALSE");
    assert!(model._get_cell("C1").dynamic_range().is_none());
    assert!(model._get_cell("D1").dynamic_range().is_none());
    for (cell, value) in [("F1", "TRUE"), ("F2", "FALSE")] {
        assert_eq!(model._get_text(cell), value, "{cell}");
        assert!(model._get_cell(cell).dynamic_range().is_none(), "{cell}");
    }
    assert!(model._get_cell("E1").dynamic_range().is_some());
}
