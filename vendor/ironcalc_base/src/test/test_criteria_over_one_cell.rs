#![allow(clippy::unwrap_used)]

use crate::dependency_index::{precedent_rects, CellKey};
use crate::name_dependencies::Names;
use crate::test::util::{edits_of, new_empty_model};
use crate::{Model, Recalculation};

fn model() -> Model<'static> {
    let mut model = new_empty_model();
    model.add_sheet("Other").unwrap();
    for row in 1..=5 {
        model._set(&format!("A{row}"), &format!("{row}"));
        model._set(&format!("B{row}"), &format!("{}", row * 10));
    }
    model._set("C1", "an urgent task");
    model._set("Other!A1", "2");
    model._set("Other!B1", "7");
    model.new_defined_name("One", None, "Sheet1!$A$2").unwrap();
    model
}

fn check(cases: &[(&str, &str)]) {
    let mut model = model();
    for (row, (formula, _)) in (1..).zip(cases) {
        model._set(&format!("H{row}"), &format!("={formula}"));
    }
    model.evaluate();
    for (row, (formula, expected)) in (1..).zip(cases) {
        assert_eq!(model._get_text(&format!("H{row}")), *expected, "{formula}");
    }
}

// The answers of Excel 2021 for the first of each function.
#[test]
fn one_cell_is_a_range_of_one_cell() {
    check(&[
        ("COUNTIF(A1,1)", "1"),
        ("COUNTIF(A1,\"1\")", "1"),
        ("COUNTIF(C1,\"*urgent*\")", "1"),
        ("COUNTIF(C1,\"*late*\")", "0"),
        ("COUNTIF((A1),1)", "1"),
        ("COUNTIFS(A1,1,B1,10)", "1"),
        ("SUMIF(A1,1,B1)", "10"),
        ("SUMIF(A2,\">1\")", "2"),
        ("SUMIF(A1,1,B1:B3)", "10"),
        ("SUMIFS(B1,A1,1)", "10"),
        ("SUMIFS(B1,A1,2)", "0"),
        ("AVERAGEIF(A1,1,B1)", "10"),
        ("AVERAGEIFS(B2,A2,2)", "20"),
        ("MAXIFS(B1,A1,1)", "10"),
        ("MINIFS(B2,A2,2)", "20"),
        ("COUNTIF(Other!A1,2)", "1"),
        ("SUMIF(Other!A1,2,Other!B1)", "7"),
        ("SUMIFS(B1:B2,A1,1)", "#VALUE!"),
    ]);
}

#[test]
fn a_reference_that_a_function_a_name_or_an_at_gives_is_one_cell_too() {
    check(&[
        ("COUNTIF(INDEX(A1:A3,2),2)", "1"),
        ("COUNTIF(OFFSET(A1,1,0),2)", "1"),
        ("COUNTIF(INDIRECT(\"A2\"),2)", "1"),
        ("COUNTIF(One,2)", "1"),
        ("SUMIF(One,2,INDEX(B1:B3,2))", "20"),
        ("COUNTIF(@A1,1)", "1"),
    ]);
}

// The answers of Excel. IFERROR gives the value of a cell, which Excel does not even let in.
#[test]
fn a_choice_a_lookup_or_a_variable_gives_the_cell_it_stands_for() {
    check(&[
        ("COUNTIF(CHOOSE(1,A1),1)", "1"),
        ("COUNTIF(IF(TRUE,A1),1)", "1"),
        ("COUNTIF(XLOOKUP(1,A1:A5,A1:A5),1)", "1"),
        ("LET(c,A1,COUNTIF(c,1))", "1"),
        ("LET(c,A1,d,c,COUNTIF(d,1)+d)", "2"),
        ("LET(c,One,COUNTIF(c,2))", "1"),
        ("LAMBDA(c,COUNTIF(c,1))(A1)", "1"),
        ("LET(r,A1:A5,SUMIF(r,\">0\",B1))", "150"),
        ("LET(s,B1:B5,SUMIF(A1:A5,\">0\",INDEX(s,1)))", "150"),
        ("SUMIF(A1:A5,\">0\",CHOOSE(1,B1,C1))", "150"),
        ("SUMIF(A1:A5,1,IF(TRUE,B1:B5))", "10"),
        ("COUNTIF(IFERROR(A1,0),1)", "#VALUE!"),
        ("LET(c,A1+0,COUNTIF(c,1))", "#VALUE!"),
    ]);
}

// Excel gives 1 for the first and 48.16 for the last of these.
#[test]
fn a_variable_keeps_the_cell_that_a_function_picks() {
    check(&[
        ("LET(c,IF(TRUE,A1),COUNTIF(c,1))", "1"),
        ("LET(c,(IF(FALSE,B1,A1)),COUNTIF(c,1)+c)", "2"),
        ("LET(c,IFS(FALSE,B1,TRUE,A1),COUNTIF(c,1))", "1"),
        ("LET(c,SWITCH(2,1,B1,2,A1),COUNTIF(c,1))", "1"),
        ("LET(c,CHOOSE(2,B1,A1),COUNTIF(c,1))", "1"),
        ("LET(c,XLOOKUP(20,B1:B5,A1:A5),COUNTIF(c,2))", "1"),
        ("LET(c,XLOOKUP(9,A1:A5,B1:B5,A1),COUNTIF(c,1)+c)", "2"),
        ("LET(c,XLOOKUP(9,A1:A5,B1:B5,One),COUNTIF(c,2))", "1"),
        (
            "LET(c,XLOOKUP(9,A1:A5,B1:B5,IF(TRUE,A1)),COUNTIF(c,1))",
            "1",
        ),
        ("LET(c,INDEX(A1:A5,2),COUNTIF(c,2))", "1"),
        ("LET(c,IF(TRUE,IF(TRUE,INDEX(A1:A5,2))),COUNTIF(c,2))", "1"),
        ("LET(c,IF(TRUE,One),COUNTIF(c,2))", "1"),
        ("LET(c,A1,d,IF(TRUE,c),COUNTIF(d,1))", "1"),
        ("LAMBDA(c,COUNTIF(c,1))(IF(TRUE,A1))", "1"),
        ("LET(s,IF(TRUE,B1),SUMIF(A1:A5,\">0\",s))", "150"),
        ("ROUND(LET(c,IF(TRUE,C1),NPV(0.1,c,B1:B3)),2)", "48.16"),
    ]);
}

#[test]
fn a_variable_keeps_no_cell_where_a_function_gives_a_value() {
    check(&[
        ("LET(c,IF(TRUE,A1+0),COUNTIF(c,1))", "#VALUE!"),
        (
            "LET(c,IF(LET(d,IF(TRUE,A1),d=1),1),COUNTIF(c,1))",
            "#VALUE!",
        ),
        ("LET(c,IFERROR(A1,0),COUNTIF(c,1))", "#VALUE!"),
        ("LET(c,XLOOKUP(9,A1:A5,A1:A5,7),COUNTIF(c,7))", "#VALUE!"),
        ("LET(c,IF(FALSE,A1),c)", "FALSE"),
    ]);
}

#[test]
fn a_variable_set_to_a_choice_has_the_value_it_had() {
    check(&[
        ("LET(x,IF(TRUE,INDEX(B1:B5,{1;2})),SUM(x))", "30"),
        ("LET(x,INDEX(B1:B5,{1;2}),SUM(x))", "30"),
        ("LET(x,IF(TRUE,B1:B3),SUM(x))", "60"),
        ("LET(x,IF({TRUE;FALSE},B1,B2),SUM(x))", "30"),
        ("LET(x,IF(TRUE,OFFSET(B1,1,0)),x+1)", "21"),
        ("LET(x,INDEX(B1:B5,2),x&\"\")", "20"),
        ("LET(x,IF(TRUE,C1),x)", "an urgent task"),
        ("LET(x,XLOOKUP({1;9},A1:A5,B1:B5,A2),SUM(x))", "12"),
        ("LET(x,XLOOKUP(9,A1:A5,B1:B5,B1:B3),SUM(x))", "60"),
        (
            "LET(x,XLOOKUP(9,A1:A5,B1:B5,INDEX(B1:B5,{1;2})),SUM(x))",
            "30",
        ),
    ]);
}

#[test]
fn a_variable_keeps_the_at_of_what_a_function_picks() {
    let mut model = model();
    for row in [2, 3, 9] {
        model._set(
            &format!("H{row}"),
            "=LET(x,XLOOKUP(9,$A$1:$A$5,$B$1:$B$5,@$B$1:$B$3),SUM(x))",
        );
        model._set(&format!("J{row}"), "=LET(x,IF(TRUE,@$B$1:$B$3),SUM(x))");
    }
    model.evaluate();
    for column in ["H", "J"] {
        assert_eq!(model._get_text(&format!("{column}2")), "20");
        assert_eq!(model._get_text(&format!("{column}3")), "30");
        assert_eq!(model._get_text(&format!("{column}9")), "#VALUE!");
    }
}

#[test]
fn an_at_leaves_the_cell_in_the_row_of_the_formula() {
    let mut model = model();
    for cell in ["H3", "H4", "H9"] {
        model._set(cell, "=COUNTIF(@$A$1:$A$5,3)");
    }
    model.evaluate();
    assert_eq!(model._get_text("H3"), "1");
    assert_eq!(model._get_text("H4"), "0");
    assert_eq!(model._get_text("H9"), "#VALUE!");
}

#[test]
fn a_value_is_still_refused() {
    check(&[
        ("COUNTIF(5,5)", "#VALUE!"),
        ("COUNTIF(A1*1,1)", "#VALUE!"),
        ("COUNTIF({1,2},1)", "#VALUE!"),
        ("SUMIF(A1:A3,1,5)", "#VALUE!"),
        ("SUMIF(5,5,B1)", "#VALUE!"),
        ("SUMIFS(5,A1,1)", "#VALUE!"),
        ("MAXIFS(B1,5,5)", "#VALUE!"),
        ("COUNTIF(NA(),1)", "#N/A"),
    ]);
}

// Excel gives 20 for the first: the range to add takes the shape of the range of the criterion.
#[test]
fn the_range_to_add_takes_the_shape_of_the_criteria_range() {
    check(&[
        ("SUMIF(A1:A3,2,B1)", "20"),
        ("SUMIF(A1:A5,\">1\",B1:B2)", "140"),
        ("SUMIF(A1:A2,\">0\",B1:B5)", "30"),
        ("AVERAGEIF(A1:A5,\">3\",B1)", "45"),
        ("SUMIF(A:A,\">3\",B1)", "90"),
        ("SUMIF(A:A,3,B2)", "40"),
        ("SUMIF(A1:A3,\">0\",B1048575)", "0"),
        ("SUMIF(A1:A3,3,INDEX(B1:B2,2))", "40"),
    ]);
}

fn set(model: &mut Model, cell: &str, value: &str) -> CellKey {
    model._set(cell, value);
    let reference = model._parse_reference(cell);
    (reference.sheet, reference.row, reference.column)
}

#[test]
fn an_edit_of_a_cell_that_is_read_reaches_the_formula() {
    let mut model = model();
    model._set("H1", "=COUNTIF(C1,\"*urgent*\")");
    model._set("H2", "=SUMIF(Other!A1,2,Other!B1)");
    model._set("H3", "=SUMIF(A1:A3,\">0\",B1)");
    model._set("H4", "=AVERAGEIF(A1:A3,3,INDEX(B1:B2,2))");
    model.evaluate_indexed();
    for (cell, value, formula, expected) in [
        ("C1", "done", "H1", "0"),
        ("Other!B1", "8", "H2", "8"),
        // B3 and B4 are not written in the formulas.
        ("B3", "100", "H3", "130"),
        ("B4", "50", "H4", "50"),
    ] {
        let edited = set(&mut model, cell, value);
        model.evaluate_incremental(&edits_of(&[edited]));
        assert_eq!(model.last_recalculation(), Recalculation::Incremental);
        assert_eq!(model._get_text(formula), expected, "{formula} after {cell}");
    }
}

// B3 is in none of these but the last, and Excel gives 1119 for each after the edit.
#[test]
fn an_edit_reaches_a_range_whose_size_the_formula_does_not_say() {
    let formulas = [
        "=LET(r,A1:A5,SUMIF(r,\">0\",B1))",
        "=SUMIF(D1#,\">0\",B1)",
        "=LAMBDA(r,SUMIF(r,\">0\",B1))(A1:A5)",
        "=SUMIF(A1:A5,\">0\",CHOOSE(1,B1,C1))",
        "=SUMIF(IF(TRUE,A1:A5),\">0\",IF(TRUE,B1))",
        "=SUMIF(A1:A5,\">0\",XLOOKUP(1,A1:A2,B1:B2))",
        "=SUMIF(LET(r,A1:A5,r),\">0\",B1)",
        "=5*AVERAGEIF(LET(r,A1:A5,r),\">0\",B1)",
        "=5*LET(r,A1:A5,AVERAGEIF(r,\">0\",B1))",
        "=LET(s,B1:B5,SUMIF(A1:A5,\">0\",INDEX(s,1)))",
        "=LET(s,IF(TRUE,B1),SUMIF(A1:A5,\">0\",s))",
        "=LET(s,INDEX(B1:B2,1),t,s,SUMIF(A1:A5,\">0\",t))",
        "=LAMBDA(s,SUMIF(A1:A5,\">0\",s))(XLOOKUP(1,A1:A2,B1:B2))",
    ];
    let mut model = model();
    model._set("D1", "=SEQUENCE(5)");
    for (row, formula) in (1..).zip(formulas) {
        model._set(&format!("H{row}"), formula);
    }
    model.evaluate_indexed();
    for (row, formula) in (1..).zip(formulas) {
        assert_eq!(model._get_text(&format!("H{row}")), "150", "{formula}");
    }
    let edited = set(&mut model, "B3", "999");
    model.evaluate_incremental(&edits_of(&[edited]));
    for (row, formula) in (1..).zip(formulas) {
        assert_eq!(model._get_text(&format!("H{row}")), "1119", "{formula}");
    }
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
}

// Two sums fill two cells, so an edit that reaches them evaluates the workbook in full; one
// that does not must leave them alone.
#[test]
fn an_edit_elsewhere_does_not_reach_sums_over_a_variable() {
    let mut model = model();
    model._set("H1", "=LET(r,A1:A5,SUMIF(r,{1;3},B1))");
    model._set("J1", "=LAMBDA(r,SUMIF(r,{1;3},B1))(A1:A5)");
    model.evaluate_indexed();
    let edited = set(&mut model, "F9", "1");
    model.evaluate_incremental(&edits_of(&[edited]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    let edited = set(&mut model, "B3", "999");
    model.evaluate_incremental(&edits_of(&[edited]));
    for (cell, expected) in [("H1", "10"), ("H2", "999"), ("J1", "10"), ("J2", "999")] {
        assert_eq!(model._get_text(cell), expected, "{cell}");
    }
}

// The variables of these hold what the formula does not say, so every edit evaluates them. They
// give one value, which takes no full evaluation.
#[test]
fn a_volatile_sum_over_a_variable_does_not_evaluate_the_workbook() {
    let mut model = model();
    model._set("D1", "=SEQUENCE(5)");
    model._set("H1", "=LET(r,D1#,SUMIF(r,\">0\",B1))");
    model._set("H2", "=IFERROR(LAMBDA(r,SUMIF(r,\">0\",B1))(D1#),0)");
    model._set("H3", "=LET(r,OFFSET(A1,0,0,5),SUM(r)+COUNTIF(r,\">0\"))");
    model.evaluate_indexed();
    for (cell, value) in [("F9", "1"), ("B3", "999")] {
        let edited = set(&mut model, cell, value);
        model.evaluate_incremental(&edits_of(&[edited]));
        assert_eq!(
            model.last_recalculation(),
            Recalculation::Incremental,
            "{cell}"
        );
    }
    for (cell, expected) in [("H1", "1119"), ("H2", "1119"), ("H3", "20")] {
        assert_eq!(model._get_text(cell), expected, "{cell}");
    }
}

// A volatile formula is evaluated after every edit, so a column of these would be slow.
#[test]
fn a_range_to_add_that_a_function_picks_is_read_without_being_volatile() {
    let node = |formula: &str| {
        let mut model = model();
        model._set("H1", formula);
        let cell = model._parse_reference("H1");
        let formula = model._get_cell("H1").get_formula().unwrap();
        model.parsed_formulas[cell.sheet as usize][formula as usize]
            .0
            .clone()
    };
    let reads = |formula: &str| {
        let cell = (0, 1, 8);
        precedent_rects(&node(formula), cell, cell, Names::untold())
    };
    let sums = reads("=SUMIF($A$1:$A$3,\">0\",INDEX($B$1:$C$2,0,MATCH(5,$E$1:$F$1,0)))").unwrap();
    assert!(sums.contains(&(0, 1, 2, 4, 3)), "{sums:?}");
    for formula in [
        "=SUMIF($A$1:$A$3,\">0\",CHOOSE($E$1,$B$1,$C$1))",
        "=SUMIF($A$1:$A$3,\">0\",IF($E$1,$B$1:$B$2,$C$1))",
        "=SUMIF($A$1:$A$3,\">0\",XLOOKUP($E$1,$A$1:$C$1,$B$1:$D$1))",
        "=SUMIF(IF($E$1,$A$1:$A$3),\">0\",$B$1)",
        "=LET(r,$A$1:$A$3,SUMIF(r,\">0\",$B$1))",
        "=LET(r,$A$1:$A$3,s,r,SUMIF(s,\">0\",$B$1))",
        "=LET(s,$B$1:$B$2,SUMIF($A$1:$A$3,\">0\",INDEX(s,1)))",
        "=LAMBDA(r,SUMIF(r,\">0\",$B$1))($A$1:$A$3)",
        "=LET(r,$A$1,LET(r,$A$1:$A$3,SUMIF(r,\">0\",$B$1)))",
        "=LET(r,$A$1,LAMBDA(r,SUMIF(r,\">0\",$B$1))($A$1:$A$3))",
    ] {
        let sums = reads(formula).unwrap();
        let reads_b3 = |&(_, row1, column1, row2, column2)| {
            row1 <= 3 && row2 >= 3 && column1 <= 2 && column2 >= 2
        };
        assert!(sums.iter().any(reads_b3), "{formula}: {sums:?}");
    }
    for formula in [
        "=SUMIF($A$1:$A$3,\">0\",OFFSET($B$1,1,0))",
        "=SUMIF(D1#,\">0\",$B$1)",
        "=LET(r,D1#,SUMIF(r,\">0\",$B$1))",
        // The parameter hides the variable, and MAP does not say what it holds.
        "=LET(r,$A$1,MAP($A$1:$A$3,LAMBDA(r,SUMIF(r,\">0\",$B$1))))",
    ] {
        assert!(reads(formula).is_none(), "{formula}");
    }
}
