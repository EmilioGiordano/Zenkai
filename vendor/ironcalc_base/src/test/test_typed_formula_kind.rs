#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::Model;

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

fn model_with_two_columns() -> Model<'static> {
    let mut model = new_empty_model();
    for (cell, value) in [
        ("C1", "1"),
        ("C2", "-2"),
        ("C3", "3"),
        ("D1", "10"),
        ("D2", "20"),
        ("D3", "30"),
    ] {
        model._set(cell, value);
    }
    model
}

// Excel saves each of these as a dynamic array: read as a plain formula it would take one cell
// of each range.
#[test]
fn formulas_a_plain_one_would_not_read_back_are_dynamic_arrays() {
    let mut model = model_with_two_columns();
    let cases = [
        ("A1", "=SUM(ABS(C1:C3))", "6"),
        ("A2", "=MAX(ABS(C1:C3))", "3"),
        ("A3", "=SUM((C1:C3>1)*1)", "1"),
        ("A4", "=SUM(C1:C3*D1:D3)", "60"),
        ("A5", "=INDEX(D1:D3,MATCH(1,(C1:C3<0)*1,0))", "20"),
        ("A6", "=SUM(IFERROR(D1:D3,0))", "60"),
        ("A7", "=1+SUM(ABS(C1:C3))", "7"),
        ("A8", "=SUM(ABS(@C1:C3))+SUM(ABS(C1:C3))", "#VALUE!"),
        ("A9", "=IMSUM(D1:D3*1)", "60"),
    ];
    for (cell, formula, _) in cases {
        model._set(cell, formula);
    }
    model.evaluate();
    for (cell, formula, value) in cases {
        assert_eq!(
            model._get_cell(cell).dynamic_range(),
            Some((1, 1)),
            "{cell}: {formula}"
        );
        assert_eq!(model._get_text(cell), value, "{cell}: {formula}");
        assert_eq!(model._get_formula(cell), formula);
    }
}

#[test]
fn formulas_read_back_as_they_are_stay_plain() {
    let mut model = model_with_two_columns();
    let formulas = [
        "=SUM(C1:C3)",
        "=SUM(C1:C3)*2",
        "=IMSUM(C1:C3,D1)",
        "=IMPRODUCT(C1:C3)",
        "=VLOOKUP(C1,C:D,2,0)",
        "=INDEX(C1:C3,2)",
        "=INDEX(D1:D3,MATCH(C1,C1:C3,0))",
        "=IF(C1>0,C1,D1)",
        "=IFERROR(VLOOKUP(C1,C:D,2,0),0)",
        "=SUMIF(C:C,C1,D:D)",
        "=COUNTIF(C1:C3,\">1\")",
        "=SUMPRODUCT(ABS(C1:C3))",
        "=SUMPRODUCT((C1:C3>1)*D1:D3)",
        "=SUM(ABS(@C1:C3))",
        "=SUM(IF($C$1=1,C1:C3,D1:D3))",
    ];
    for formula in formulas {
        model._set("A1", formula);
        assert_eq!(
            model._get_cell("A1").dynamic_range(),
            None,
            "{formula} is not a dynamic array"
        );
        assert_eq!(model._get_formula("A1"), formula);
    }
}

// A name counts as what it points at, however its address is written.
#[test]
fn a_formula_that_computes_on_a_name_of_a_range_is_a_dynamic_array() {
    let mut model = model_with_two_columns();
    model.add_sheet("My data").unwrap();
    for address in [
        "Sheet1!$C$1:$C$3",
        "Sheet1!C1:C3",
        "Sheet1!C$1:$C3",
        "Sheet1!$C:$C",
        "'My data'!$C$1:$C$3",
    ] {
        model.new_defined_name("rates", None, address).unwrap();
        for formula in [
            "=SUM(rates*2)",
            "=SUM((rates=\"x\")*1)",
            "=MAX(rates-rates)",
            "=SUM(ABS(rates))",
        ] {
            model._set("A1", formula);
            let size = model._get_cell("A1").dynamic_range();
            assert_eq!(size, Some((1, 1)), "{address}: {formula}");
        }
        model._set("A1", "=SUM(rates)");
        assert_eq!(model._get_cell("A1").dynamic_range(), None, "{address}");
        model.delete_defined_name("rates", None).unwrap();
    }
    for address in ["Sheet1!$C$1", "Sheet1!C1", "'My data'!$C$1"] {
        model.new_defined_name("rate", None, address).unwrap();
        for formula in ["=SUM(rate*2)", "=ABS(rate)", "=rate*2"] {
            model._set("A1", formula);
            let size = model._get_cell("A1").dynamic_range();
            assert_eq!(size, None, "{address}: {formula}");
        }
        model.delete_defined_name("rate", None).unwrap();
    }
}

#[test]
fn a_formula_that_computes_on_a_spill_reference_is_a_dynamic_array() {
    let mut model = model_with_two_columns();
    model._set("F1", "=SEQUENCE(3)");
    model._set("A1", "=SUM(F1#*2)");
    model._set("A2", "=SUM(F1#)");
    model.evaluate();
    assert_eq!(model._get_cell("A1").dynamic_range(), Some((1, 1)));
    assert_eq!(model._get_cell("A2").dynamic_range(), None);
    assert_eq!(model._get_text("A1"), "12");
    assert_eq!(model._get_text("A2"), "6");
    assert_eq!(model._get_formula("A1"), "=SUM(F1#*2)");
}

#[test]
fn cells_above_a_choice_that_spills_read_its_spill() {
    let mut model = model_with_two_columns();
    model._set("A1", "=F4");
    model._set("F2", "=SWITCH(1,1,C1:C3)");
    model.evaluate();
    assert_eq!(model._get_cell("F2").dynamic_range(), Some((1, 3)));
    assert_eq!(model._get_text("F4"), "3");
    assert_eq!(model._get_text("A1"), "3");
}

fn model_with_names() -> Model<'static> {
    let mut model = model_with_two_columns();
    for (name, formula) in [
        ("Start", "Sheet1!$C$1"),
        ("Rates", "Sheet1!$C$1:$C$3"),
        ("Whole", "Sheet1!$D:$D"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model
}

// An operator computes on the whole array or range a name gives, so read back as a plain formula it
// would take one cell of it.
#[test]
fn a_formula_that_computes_on_a_name_with_a_formula_is_a_dynamic_array() {
    let mut model = model_with_two_columns();
    for (name, formula) in [
        ("Zone", "=OFFSET(Sheet1!$C$1,0,0,3,1)"),
        ("List", "={1,2,3}"),
        ("Share", "=0.5"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    for (formula, size, value) in [
        ("=SUM(Zone*2)", Some((1, 1)), "4"),
        ("=SUM(ABS(Zone))", Some((1, 1)), "6"),
        ("=1+SUM(List*2)", Some((1, 1)), "13"),
        ("=SUM(Zone)", None, "2"),
        ("=SUM(Share*2)", None, "1"),
    ] {
        model._set("A2", formula);
        model.evaluate();
        let cell = model._get_cell("A2");
        assert_eq!(cell.dynamic_range(), size, "{formula}");
        assert!(!model.may_spill(0, cell), "{formula}");
        assert_eq!(model._get_text("A2"), value, "{formula}");
        assert_eq!(model._get_formula("A2"), formula);
    }
}

#[test]
fn a_formula_over_a_name_of_an_error_is_plain() {
    let mut model = new_empty_model();
    model.new_defined_name("Missing", None, "=#N/A").unwrap();
    for (formula, value) in [
        ("=Missing", "#N/A"),
        ("=ABS(Missing)", "#N/A"),
        ("=IFNA(Missing,3)", "3"),
    ] {
        model._set("A1", formula);
        model.evaluate();
        assert_eq!(model._get_cell("A1").dynamic_range(), None, "{formula}");
        assert_eq!(model._get_text("A1"), value, "{formula}");
    }
}

// What a name points at counts wherever the name is, under a sign, an operator or a function.
#[test]
fn a_formula_over_a_name_of_one_cell_is_plain() {
    let mut model = model_with_names();
    for formula in [
        "=Start",
        "=-Start",
        "=Start*2",
        "=LEN(\"x\"&Start)",
        "=IF(Start>0,Start,0)",
        "=COUNTIF(D1:D3,Start)",
        "=COUNTIFS(D:D,\">=\"&Start)",
        "=SUMIFS(D:D,C:C,\">=\"&Start,C:C,\"<=\"&-Start)",
        "=COUNTIFS(D:D,\">=\"&D1)",
        "=COUNTIFS(D:D,\">=\"&INDEX(D1:D9,2))",
        "=SUM(Rates)",
        "=N(Rates)",
    ] {
        model._set("A1", formula);
        assert_eq!(model._get_cell("A1").dynamic_range(), None, "{formula}");
        assert_eq!(model._get_formula("A1"), formula);
    }
}

// Excel saves these as dynamic arrays, as INDEX may give a range, but they are evaluated with the
// plain ones until they do.
#[test]
fn a_criterion_an_index_gives_is_taken_for_one_value() {
    let mut model = model_with_names();
    model._set("B1", "2");
    for formula in [
        "=COUNTIF(D1:D3,INDEX(D1:D3,B1))",
        "=COUNTIFS(D:D,\">=\"&INDEX(D1:D9,B1))",
        "=SUMIFS(D:D,C:C,\">=\"&OFFSET(C1,1,0,B1-1))",
        "=AVERAGEIF(C:C,INDIRECT(\"C\"&B1),D:D)",
    ] {
        model._set("A1", formula);
        model.evaluate();
        let cell = model._get_cell("A1");
        assert_eq!(cell.dynamic_range(), Some((1, 1)), "{formula}");
        assert!(!model.may_spill(0, cell), "{formula}");
    }
    model._set("A1", "=INDEX(D1:D9,B1)");
    assert!(model.may_spill(0, model._get_cell("A1")));
}

#[test]
fn a_criterion_an_index_gives_as_a_range_spills() {
    let mut model = model_with_names();
    model._set("B1", "2");
    model._set("A1", "=F3");
    model._set("F1", "=COUNTIF(D1:D3,\"<=\"&INDEX(D1:D3,B1))");
    model.evaluate();
    assert_eq!(model._get_text("F1"), "2");
    assert_eq!(model._get_text("A1"), "0");
    model._set("B1", "0");
    model.evaluate();
    let shown = ["F1", "F2", "F3", "A1"].map(|cell| model._get_text(cell));
    assert_eq!(shown, ["1", "2", "3", "3"]);
}

#[test]
fn a_formula_over_a_name_of_a_range_spills() {
    let mut model = model_with_names();
    model._set("F1", "=Rates*2");
    model._set("G1", "=COUNTIF(Rates,\">=\"&Rates)");
    model._set("H1", "=COUNTIFS(C1:C3,--Rates)");
    model.evaluate();
    for cell in ["F1", "G1", "H1"] {
        assert_eq!(
            model._get_cell(cell).dynamic_range(),
            Some((1, 3)),
            "{cell}"
        );
    }
    let column =
        |column: &str| ["1", "2", "3"].map(|row| model._get_text(&format!("{column}{row}")));
    assert_eq!(column("F"), ["2", "-4", "6"]);
    assert_eq!(column("G"), ["2", "3", "1"]);
    assert_eq!(column("H"), ["1", "1", "1"]);
}
