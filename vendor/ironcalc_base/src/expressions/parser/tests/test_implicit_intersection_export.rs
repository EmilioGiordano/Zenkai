use std::collections::HashMap;

use crate::expressions::{
    parser::{
        stringify::{to_excel_array_string, to_excel_string},
        tests::utils::{new_parser, to_english_localized_string},
    },
    types::CellReferenceRC,
};

use crate::expressions::parser::static_analysis::add_implicit_intersection;

// Round-trips a formula the way an xlsx import/export does:
//   1. parse the Excel formula
//   2. add the automatic implicit intersection operators (the import step)
//   3. check the internal representation (where every II is shown as `@`)
//   4. stringify back to Excel and check we get `expected_excel`
//
// The interesting bit is step 4: an explicit `@` (`_xlfn.SINGLE`) sitting in a
// *vector* argument (GCD, LCM, SUM, ...) must be preserved, because on the next
// import nothing would re-insert it. An `@` in a *scalar* context (SIN, the
// formula root, ...) is dropped, because the import re-adds it automatically.
fn check(cases: &[(&str, &str, &str)]) {
    check_with_names(&[], cases);
}

fn check_with_names(names: &[(&str, &str)], cases: &[(&str, &str, &str)]) {
    let worksheets = vec!["Sheet1".to_string(), "My data".to_string()];
    let names = names
        .iter()
        .map(|(name, formula)| (name.to_string(), None, formula.to_string()))
        .collect();
    let mut parser = new_parser(worksheets, names, HashMap::new());

    // Reference cell is Sheet1!A1
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };

    for (excel_input, internal, expected_excel) in cases {
        let mut t = parser.parse(excel_input, &cell_reference);
        add_implicit_intersection(&mut t, true);

        let r = to_english_localized_string(&t, &cell_reference);
        assert_eq!(&r, internal, "internal form of `{excel_input}`");

        let excel_formula = to_excel_string(&t, &cell_reference);
        assert_eq!(
            &excel_formula, expected_excel,
            "Excel export of `{excel_input}`"
        );
    }
}

// GCD/LCM accept ranges (vector arguments), so an explicit `@` on a range argument
// is meaningful and must survive the export. This is the regression behind the
// LCM_GCD_minimal calc test: dropping `_xlfn.SINGLE` turned `@J:J` into the whole
// column, making LCM collapse to 0 and GCD to 1.
#[test]
fn gcd_lcm_keep_explicit_intersection() {
    check(&[
        (
            "GCD(A1,B1,_xlfn.SINGLE(J1:J10))",
            "GCD(A1,B1,@J1:J10)",
            "GCD(A1,B1,_xlfn.SINGLE(J1:J10))",
        ),
        (
            "LCM(A1,B1,_xlfn.SINGLE(J1:J10))",
            "LCM(A1,B1,@J1:J10)",
            "LCM(A1,B1,_xlfn.SINGLE(J1:J10))",
        ),
        // Full-column form, exactly as in the failing workbook.
        (
            "LCM(A1,B1,_xlfn.SINGLE(J:J))",
            "LCM(A1,B1,@J:J)",
            "LCM(A1,B1,_xlfn.SINGLE(J:J))",
        ),
    ]);
}

// SUM is also a vector argument: the explicit operator must be preserved.
#[test]
fn sum_keeps_explicit_intersection() {
    check(&[
        (
            "SUM(_xlfn.SINGLE(A1:A10))",
            "SUM(@A1:A10)",
            "SUM(_xlfn.SINGLE(A1:A10))",
        ),
        (
            "SUM(A1:A10,_xlfn.SINGLE(B1:B10))",
            "SUM(A1:A10,@B1:B10)",
            "SUM(A1:A10,_xlfn.SINGLE(B1:B10))",
        ),
    ]);
}

// SHEET and SHEETS take a reference: the import leaves a range argument alone, and an
// explicit `@` on it is kept on export.
#[test]
fn sheet_functions_take_a_reference() {
    check(&[
        ("_xlfn.SHEET(A1:B2)", "SHEET(A1:B2)", "_xlfn.SHEET(A1:B2)"),
        (
            "_xlfn.SHEETS(A1:B2)",
            "SHEETS(A1:B2)",
            "_xlfn.SHEETS(A1:B2)",
        ),
        (
            "_xlfn.SHEET(_xlfn.SINGLE(A1:B2))",
            "SHEET(@A1:B2)",
            "_xlfn.SHEET(_xlfn.SINGLE(A1:B2))",
        ),
        (
            "_xlfn.SHEETS(_xlfn.SINGLE(A1:B2))",
            "SHEETS(@A1:B2)",
            "_xlfn.SHEETS(_xlfn.SINGLE(A1:B2))",
        ),
    ]);
}

// In a scalar context the operator is redundant: the import re-inserts it, so the
// export drops `_xlfn.SINGLE`. This is the behaviour we must NOT lose for vector
// arguments above.
#[test]
fn scalar_context_drops_redundant_intersection() {
    check(&[
        // SIN forces intersection on its argument anyway.
        ("SIN(_xlfn.SINGLE(A1:A10))", "SIN(@A1:A10)", "SIN(A1:A10)"),
        // The formula root is a scalar context.
        ("_xlfn.SINGLE(A1:A10)", "@A1:A10", "A1:A10"),
    ]);
}

// A `@` on something that is already a single cell is kept (Excel would not
// re-add it, and `add_implicit_intersection` does not either).
#[test]
fn explicit_intersection_on_single_cell_is_kept() {
    check(&[
        ("_xlfn.SINGLE(A1)", "@A1", "_xlfn.SINGLE(A1)"),
        ("SUM(_xlfn.SINGLE(A1))", "SUM(@A1)", "SUM(_xlfn.SINGLE(A1))"),
    ]);
}

// The same range `@J:J` is exported differently depending on the surrounding
// function: kept inside the vector argument of LCM, dropped inside the scalar
// argument of SIN.
#[test]
fn same_range_depends_on_context() {
    check(&[
        (
            "LCM(_xlfn.SINGLE(J:J))",
            "LCM(@J:J)",
            "LCM(_xlfn.SINGLE(J:J))",
        ),
        ("SIN(_xlfn.SINGLE(J:J))", "SIN(@J:J)", "SIN(J:J)"),
    ]);
}

#[test]
fn sumif_unique() {
    let test_str = r#"LARGE(SUMIF(E2:E7,UNIQUE(FILTER(E2:E7,E2:E7<>""))),B27)"#;
    let test_excel = r#"LARGE(SUMIF(E2:E7,_xlfn.UNIQUE(_xlfn._xlws.FILTER(E2:E7,E2:E7<>""))),B27)"#;
    let shown = test_str.replace("UNIQUE", "@UNIQUE");
    check(&[(test_excel, &shown, test_excel)]);
}

// Nested redundant operators must collapse completely. After dropping the outer
// `@` in a scalar context the child is still in that same scalar context, so the
// cleanup must continue there: `_xlfn.SINGLE(_xlfn.SINGLE(A1:A10))` has to export
// as `A1:A10`, not `_xlfn.SINGLE(A1:A10)`.
//
// Note: this parses the formula directly (without `add_implicit_intersection`,
// which collapses double-`@` on its own) to exercise `to_excel_string`'s own
// normalization on a nested tree.
#[test]
fn nested_redundant_intersections_are_fully_removed() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let t = parser.parse("_xlfn.SINGLE(_xlfn.SINGLE(A1:A10))", &cell_reference);
    let excel_formula = to_excel_string(&t, &cell_reference);
    assert_eq!(excel_formula, "A1:A10");
}

// A plain XLOOKUP cell keeps its text through an import and an export, nested or not. One
// that can return several cells gets the `@` legacy Excel reads it with, as INDEX does, and
// an `@` the import would add again is dropped, as for a range.
#[test]
fn xlookup_in_a_plain_cell_keeps_its_text() {
    check(&[
        (
            "_xlfn.XLOOKUP(E1,A1:A3,B1:B3)",
            "XLOOKUP(E1,A1:A3,B1:B3)",
            "_xlfn.XLOOKUP(E1,A1:A3,B1:B3)",
        ),
        (
            "_xlfn.XLOOKUP(E1,A1:A3,B1:D3)",
            "@XLOOKUP(E1,A1:A3,B1:D3)",
            "_xlfn.XLOOKUP(E1,A1:A3,B1:D3)",
        ),
        (
            "SUM(IFERROR(_xlfn.XLOOKUP(E1,A1:A3,B1:D3),0))",
            "SUM(IFERROR(@XLOOKUP(E1,A1:A3,B1:D3),0))",
            "SUM(IFERROR(_xlfn.XLOOKUP(E1,A1:A3,B1:D3),0))",
        ),
        (
            "SUM(_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:D3)))",
            "SUM(@XLOOKUP(E1,A1:A3,B1:D3))",
            "SUM(_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:D3)))",
        ),
        (
            "_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:B3))",
            "@XLOOKUP(E1,A1:A3,B1:B3)",
            "_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:B3))",
        ),
        (
            "_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:D3))",
            "@XLOOKUP(E1,A1:A3,B1:D3)",
            "_xlfn.XLOOKUP(E1,A1:A3,B1:D3)",
        ),
    ]);
}

// The import adds no `@` to an array formula, so its export keeps every one.
#[test]
fn array_formulas_keep_every_intersection() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for formula in [
        "B1:B3+_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:D3))",
        "_xlfn.SINGLE(_xlfn.XLOOKUP(E1,A1:A3,B1:D3))",
        "SIN(_xlfn.SINGLE(A1:A10))",
        "_xlfn.SINGLE(A1:A10)",
    ] {
        let t = parser.parse(formula, &cell_reference);
        assert_eq!(to_excel_array_string(&t, &cell_reference), formula);
    }
}

// Parentheses round-trip through the import and export: the automatic `@` goes inside them
// and is dropped again on export.
#[test]
fn parentheses_survive_the_import_and_export() {
    check(&[
        ("(A1:A3)", "(@A1:A3)", "(A1:A3)"),
        (
            "SIN((A1:A3))+(B1*2)",
            "SIN((@A1:A3))+(B1*2)",
            "SIN((A1:A3))+(B1*2)",
        ),
        ("SUM((A1:A3))", "SUM((A1:A3))", "SUM((A1:A3))"),
        ("-(1+2)", "-(1+2)", "-(1+2)"),
    ]);
}

// Excel evaluates these arguments as arrays in a plain formula too, so nothing inside them is
// intersected, at any depth, and the formula keeps its text.
#[test]
fn array_arguments_are_never_intersected() {
    for formula in [
        "SUMPRODUCT(ABS(A1:A3))",
        "SUMPRODUCT(1*ISNUMBER(A1:A3))",
        "SUMPRODUCT((YEAR(A1:A3)=2026)*(B1:B3))",
        "SUMPRODUCT(-(ABS((A1:A3))),SQRT(ABS(B1:B3)))",
        "SUMPRODUCT(MAX((A1:A3=1)*B1:B3))",
        "SUMPRODUCT(1/COUNTIF(A1:A3,A1:A3))",
        "SUMPRODUCT((A1:A3=MAX(A1:A3))*B1:B3)",
        "SUMPRODUCT(ABS(A:A))",
        "SUM(SUMPRODUCT(ABS(A1:A3)),1)",
        "MDETERM(ABS(A1:B2))",
        "ROWS(ABS(A1:A3))",
        "SUMXMY2(ABS(A1:A3),B1:B3)",
        "SUMX2MY2(ABS(A1:A3),B1:B3)",
        "SUMX2PY2(ABS(A1:A3),B1:B3)",
        "CORREL(ABS(A1:A3),ABS(B1:B3))",
        "MODE(ABS(A1:A3))",
        "LOOKUP(2,1/ABS(A1:A3),ABS(B1:B3))",
        "MAX(INDEX(ABS(A1:A3),0))",
        "FORECAST(1,ABS(A1:A3),B1:B3)",
        "PROB(ABS(A1:A3),B1:B3,1)",
        "TTEST(ABS(A1:A3),ABS(B1:B3),1,1)",
    ] {
        check(&[(formula, formula, formula)]);
    }
}

#[test]
fn arguments_beside_an_array_argument_are_intersected() {
    check(&[
        ("SUM(ABS(A1:A3))", "SUM(ABS(@A1:A3))", "SUM(ABS(A1:A3))"),
        ("-A1:A3", "-@A1:A3", "-A1:A3"),
        (
            "ABS(A1:A3)+SUMPRODUCT(ABS(A1:A3))",
            "ABS(@A1:A3)+SUMPRODUCT(ABS(A1:A3))",
            "ABS(A1:A3)+SUMPRODUCT(ABS(A1:A3))",
        ),
        (
            "LOOKUP(ABS(C1:C3),ABS(A1:A3))",
            "LOOKUP(ABS(@C1:C3),ABS(A1:A3))",
            "LOOKUP(ABS(C1:C3),ABS(A1:A3))",
        ),
        (
            "INDEX(ABS(A1:A3),C1:C3)",
            "@INDEX(ABS(A1:A3),@C1:C3)",
            "INDEX(ABS(A1:A3),C1:C3)",
        ),
        (
            "MMULT(ABS(A1:B2),C1:D2)",
            "@MMULT(ABS(A1:B2),C1:D2)",
            "MMULT(ABS(A1:B2),C1:D2)",
        ),
    ]);
}

// A name takes an `@` where the range it points at would, however its address is written.
#[test]
fn a_name_of_a_range_is_intersected_as_the_range() {
    for address in [
        "Sheet1!$A$1:$A$3",
        "Sheet1!A1:A3",
        "Sheet1!$A1:A$3",
        "Sheet1!$A:$A",
        "Sheet1!$1:$3",
        "'My data'!$A$1:$A$3",
        "$A$1:$A$3",
    ] {
        check_with_names(
            &[("rates", address)],
            &[
                ("SUM(rates)", "SUM(rates)", "SUM(rates)"),
                ("SUM(rates*2)", "SUM(@rates*2)", "SUM(rates*2)"),
                (
                    "SUM(-(-(rates=\"x\")))",
                    "SUM(-(-(@rates=\"x\")))",
                    "SUM(-(-(rates=\"x\")))",
                ),
                ("MAX(rates-rates)", "MAX(@rates-@rates)", "MAX(rates-rates)"),
                (
                    "SUMPRODUCT(rates*2)",
                    "SUMPRODUCT(rates*2)",
                    "SUMPRODUCT(rates*2)",
                ),
            ],
        );
    }
    for address in [
        "Sheet1!$A$1",
        "Sheet1!A1",
        "'My data'!$A$1",
        "0.5",
        "\"a:B1\"",
    ] {
        check_with_names(
            &[("rate", address)],
            &[
                ("SUM(rate*2)", "SUM(rate*2)", "SUM(rate*2)"),
                ("rate", "rate", "rate"),
            ],
        );
    }
}

#[test]
fn a_spill_reference_is_intersected_as_a_range() {
    check(&[
        (
            "SUM(_xlfn.ANCHORARRAY(A1)*2)",
            "SUM(@A1#*2)",
            "SUM(_xlfn.ANCHORARRAY(A1)*2)",
        ),
        (
            "SUM(_xlfn.ANCHORARRAY(A1))",
            "SUM(A1#)",
            "SUM(_xlfn.ANCHORARRAY(A1))",
        ),
        (
            "SUMPRODUCT(_xlfn.ANCHORARRAY(A1)*2)",
            "SUMPRODUCT(A1#*2)",
            "SUMPRODUCT(_xlfn.ANCHORARRAY(A1)*2)",
        ),
        (
            "SUM(_xlfn.SINGLE(_xlfn.ANCHORARRAY(A1)))",
            "SUM(@A1#)",
            "SUM(_xlfn.SINGLE(_xlfn.ANCHORARRAY(A1)))",
        ),
    ]);
}

// The model keeps the text of a formula, so the `@` of a spill reference must be read back.
#[test]
fn an_intersected_spill_reference_is_read_back() {
    let mut parser = new_parser(vec!["Sheet1".to_string()], vec![], HashMap::new());
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for formula in ["@B2#", "SUM(@B2#*2)+B2#", "@B2"] {
        let node = parser.parse(formula, &cell_reference);
        assert_eq!(to_english_localized_string(&node, &cell_reference), formula);
    }
}

// The import adds none there, so dropping an explicit `@` would read the whole range.
#[test]
fn an_explicit_intersection_in_an_array_argument_is_kept() {
    check(&[
        (
            "SUMPRODUCT(ABS(_xlfn.SINGLE(A1:A3)))",
            "SUMPRODUCT(ABS(@A1:A3))",
            "SUMPRODUCT(ABS(_xlfn.SINGLE(A1:A3)))",
        ),
        (
            "ROWS(ABS(_xlfn.SINGLE(A1:A3)))",
            "ROWS(ABS(@A1:A3))",
            "ROWS(ABS(_xlfn.SINGLE(A1:A3)))",
        ),
    ]);
}

#[test]
fn functions_nested_in_an_array_argument_stay_whole() {
    let nested = format!("{}A1:A3{}", "ABS(".repeat(60), ")".repeat(60));
    let formula = format!("SUMPRODUCT({nested})");
    check(&[(formula.as_str(), formula.as_str(), formula.as_str())]);
}

// A file can hold any number of arguments, and the import looks at each before it is counted.
#[test]
fn functions_with_too_many_arguments_are_left_as_they_are() {
    for formula in [
        "FTEST(A1:A3,B1:B3,C1:C3)",
        "CORREL(A1:A3,B1:B3,C1:C3)",
        "RANK(A1,B1:B3,1,C1:C3)",
        "SUM(FREQUENCY(A1:A3,B1:B3,C1:C3))",
        "LARGE(A1:A3,1,C1:C3)",
    ] {
        check(&[(formula, formula, formula)]);
    }
}

// Pairs of a plain formula and how Excel 2021 shows it, an `@` where it takes one cell. The file
// keeps the plain formula.
fn check_shown_by_excel(cases: &[(&str, &str)]) {
    let new_names = [
        "COVARIANCE.P(",
        "T.TEST(",
        "F.TEST(",
        "CHISQ.TEST(",
        "MODE.SNGL(",
        "FORECAST.LINEAR(",
        "IFNA(",
        "XOR(",
        "SKEW.P(",
        "CONCAT(",
        "TEXTJOIN(",
        "COVARIANCE.S(",
        "MODE.MULT(",
        "IFS(",
        "SWITCH(",
        "XLOOKUP(",
    ];
    for (plain, shown) in cases {
        let in_file = new_names
            .iter()
            .fold(plain.to_string(), |text, name| {
                text.replace(name, &format!("_xlfn.{name}"))
            })
            .replace("FILTER(", "_xlfn._xlws.FILTER(");
        check(&[(&in_file, shown, &in_file)]);
    }
}

#[test]
fn array_arguments_are_shown_as_excel_shows_them() {
    for formula in [
        "ROWS(ABS(A1:A3))",
        "SUMXMY2(ABS(A1:A3),A1:A3)",
        "CORREL(ABS(A1:A3),B1:B3)",
        "PROB(ABS(A1:A3),C1:C3,1,2)",
        "IRR(-ABS(A1:A3)+2)",
        "FORECAST(4,ABS(A1:A3),B1:B3)",
        "MODE(ABS(A1:A3),2)",
        "LOOKUP(2,ABS(A1:A3),B1:B3)",
        "LOOKUP(2,A1:A3,ABS(B1:B3))",
        "MAX(INDEX(ABS(A1:A3),0))",
        "SUM(FREQUENCY(ABS(A1:A3),2))",
        "COVARIANCE.P(ABS(A1:A3),B1:B3)",
        "T.TEST(ABS(A1:A3),B1:B3,1,1)",
        "F.TEST(ABS(A1:A3),B1:B3)",
        "CHISQ.TEST(ABS(A1:A3),B1:B3)",
        "MODE.SNGL(ABS(A1:A3),2)",
        "FORECAST.LINEAR(4,ABS(A1:A3),B1:B3)",
    ] {
        check_shown_by_excel(&[(formula, formula)]);
    }
    check_shown_by_excel(&[
        ("INDEX(ABS(A1:A3),3)", "@INDEX(ABS(A1:A3),3)"),
        ("INDEX(ABS(A1:A3),0)", "@INDEX(ABS(A1:A3),0)"),
        ("MMULT(ABS(A1:A3),A1:A1)", "@MMULT(ABS(A1:A3),A1:A1)"),
    ]);
}

#[test]
fn an_operation_over_a_range_gives_one_value_where_one_is_expected() {
    check_shown_by_excel(&[("ABS(-A1:A3)", "ABS(-@A1:A3)")]);
    check(&[
        ("ABS(A1:A3*2)", "ABS(@A1:A3*2)", "ABS(A1:A3*2)"),
        (
            "ROUND((A1:A3+B1:B3)/2,0)",
            "ROUND((@A1:A3+@B1:B3)/2,0)",
            "ROUND((A1:A3+B1:B3)/2,0)",
        ),
        (
            "_xlfn.LET(_xlpm.x,A1,ABS(_xlpm.x*2))",
            "LET(x,A1,ABS(x*2))",
            "_xlfn.LET(_xlpm.x,A1,ABS(_xlpm.x*2))",
        ),
    ]);
}

#[test]
fn an_operation_over_a_range_gives_one_value_inside_a_reference_argument() {
    check_shown_by_excel(&[
        ("SUM(A1:A3*B1:B3)", "SUM(@A1:A3*@B1:B3)"),
        ("MAX(ABS(A1:A3))", "MAX(ABS(@A1:A3))"),
        ("LARGE(ABS(A1:A3),1)", "LARGE(ABS(@A1:A3),1)"),
        ("MATCH(3,ABS(A1:A3),0)", "MATCH(3,ABS(@A1:A3),0)"),
        (
            "MATCH(1,(A1:A3=3)*(B1:B3=30),0)",
            "MATCH(1,(@A1:A3=3)*(@B1:B3=30),0)",
        ),
        (
            "INDEX(A1:A3,MATCH(1,(A1:A3>0)*1,0))",
            "INDEX(A1:A3,MATCH(1,(@A1:A3>0)*1,0))",
        ),
    ]);
    check(&[
        ("SUM(-A1:A3)", "SUM(-@A1:A3)", "SUM(-A1:A3)"),
        ("SUM(A1:A3*{1,2})", "SUM(@A1:A3*{1,2})", "SUM(A1:A3*{1,2})"),
        ("SUM(A1:A3,B1)", "SUM(A1:A3,B1)", "SUM(A1:A3,B1)"),
        (
            "SUM(_xlfn.SINGLE(A1:A3)*B1:B3)",
            "SUM(@A1:A3*@B1:B3)",
            "SUM(A1:A3*B1:B3)",
        ),
    ]);
}

#[test]
fn if_and_choose_take_one_cell_to_decide_and_give_a_whole_range() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(IF(A1:A3>0,A1:A3,0))",
            "SUMPRODUCT(IF(@A1:A3>0,A1:A3,0))",
        ),
        (
            "SUMPRODUCT(IF(A1:A3>0,1,0))",
            "SUMPRODUCT(IF(@A1:A3>0,1,0))",
        ),
        (
            "SUMPRODUCT(IF($A$1=1,ABS(A1:A3),0))",
            "SUMPRODUCT(IF($A$1=1,ABS(@A1:A3),0))",
        ),
        (
            "SUMPRODUCT(CHOOSE(1,ABS(A1:A3),0))",
            "SUMPRODUCT(CHOOSE(1,ABS(@A1:A3),0))",
        ),
        (
            "SUMPRODUCT(CHOOSE(ABS(A1:A3),1,2,3))",
            "SUMPRODUCT(CHOOSE(ABS(@A1:A3),1,2,3))",
        ),
        ("SUM(IF($A$1=1,A1:A3,B1:B3))", "SUM(IF($A$1=1,A1:A3,B1:B3))"),
        // From CHOOSE.xlsx of the calculation tests, where Excel gives the sum of the three cells.
        (
            "SUM(CHOOSE(2,A9:A10,A9:A11,A9:A12))",
            "SUM(CHOOSE(2,A9:A10,A9:A11,A9:A12))",
        ),
    ]);
}

// Excel answered for ROW(A5:A7) and for IF, IFERROR and CHOOSE over ABS; an operator is read as
// they are.
#[test]
fn what_a_choice_gives_is_read_as_outside_of_the_array_argument() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(CHOOSE(1,A1:A3*2))",
            "SUMPRODUCT(CHOOSE(1,@A1:A3*2))",
        ),
        (
            "SUMPRODUCT(MAX(IF(B1>0,A1:A3*2)))",
            "SUMPRODUCT(MAX(IF(B1>0,@A1:A3*2)))",
        ),
        ("SUMPRODUCT(MAX(A1:A3*2))", "SUMPRODUCT(MAX(A1:A3*2))"),
    ]);
}

// Excel answered for ROW(B1:B9)-ROW(B1) and ROW(1:9) as the positions.
#[test]
fn offset_and_indirect_give_a_reference_per_position_inside_an_array_argument() {
    for formula in [
        "SUMPRODUCT(SUBTOTAL(103,OFFSET(B1,A1:A3-1,0)))",
        "SUMPRODUCT(SUBTOTAL(9,INDIRECT(\"B\"&A1:A3)))",
    ] {
        check_shown_by_excel(&[(formula, formula)]);
    }
}

#[test]
fn iferror_and_ifna_take_one_cell_inside_an_array_argument() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(IFERROR(ABS(A1:A3),0))",
            "SUMPRODUCT(IFERROR(ABS(@A1:A3),0))",
        ),
        ("SUMPRODUCT(IFNA(A1:A3,0))", "SUMPRODUCT(IFNA(@A1:A3,0))"),
        (
            "SUMPRODUCT(IFERROR(A1:A3*1,0))",
            "SUMPRODUCT(IFERROR(@A1:A3*1,0))",
        ),
        ("SUM(IFERROR(A1:A3*1,0))", "SUM(IFERROR(@A1:A3*1,0))"),
    ]);
}

#[test]
fn a_reference_argument_computed_on_inside_an_array_argument_takes_one_cell() {
    check_shown_by_excel(&[(
        "SUMPRODUCT(B1:B3*SUM(ABS(A1:A3)))",
        "SUMPRODUCT(B1:B3*SUM(ABS(@A1:A3)))",
    )]);
}

#[test]
fn a_position_in_the_range_if_picks_gives_one_value() {
    check_shown_by_excel(&[(
        "INDEX(IF($A$1=1,A1:A3,B1:B3),3)",
        "INDEX(IF($A$1=1,A1:A3,B1:B3),3)",
    )]);
    check(&[
        (
            "INDEX(IF($A$1=1,A1:A3,B1:C3),3)",
            "@INDEX(IF($A$1=1,A1:A3,B1:C3),3)",
            "INDEX(IF($A$1=1,A1:A3,B1:C3),3)",
        ),
        (
            "INDEX(IF($A$1=1,A1:A3,B1:B3),0)",
            "@INDEX(IF($A$1=1,A1:A3,B1:B3),0)",
            "INDEX(IF($A$1=1,A1:A3,B1:B3),0)",
        ),
    ]);
}

#[test]
fn a_function_takes_one_cell_in_a_reference_argument_inside_an_array_argument() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(MIN(ABS(A1:A3)))",
            "SUMPRODUCT(MIN(ABS(@A1:A3)))",
        ),
        (
            "SUMPRODUCT(AVERAGE(ABS(A1:A3)))",
            "SUMPRODUCT(AVERAGE(ABS(@A1:A3)))",
        ),
        (
            "SUMPRODUCT(SUM(ABS(A1:A3)))",
            "SUMPRODUCT(SUM(ABS(@A1:A3)))",
        ),
        (
            "SUMPRODUCT(COUNT(ABS(A1:A3)))",
            "SUMPRODUCT(COUNT(ABS(@A1:A3)))",
        ),
        (
            "SUMPRODUCT(MAX((A1:A3>0)*B1:B3))",
            "SUMPRODUCT(MAX((A1:A3>0)*B1:B3))",
        ),
        (
            "SUMPRODUCT(LARGE((A1:A3>0)*B1:B3,1))",
            "SUMPRODUCT(LARGE((A1:A3>0)*B1:B3,1))",
        ),
        ("SUMPRODUCT(1*AND(A1:A3>0))", "SUMPRODUCT(1*AND(A1:A3>0))"),
        (
            "SUMPRODUCT(1*ISNUMBER(MATCH(A1:A3,C1:C3,0)))",
            "SUMPRODUCT(1*ISNUMBER(MATCH(A1:A3,C1:C3,0)))",
        ),
        (
            "SUMPRODUCT(ROUND(A1:A3/2,0))",
            "SUMPRODUCT(ROUND(A1:A3/2,0))",
        ),
        (
            "SUMPRODUCT(TEXT(A1:A3,\"0\")*1)",
            "SUMPRODUCT(TEXT(A1:A3,\"0\")*1)",
        ),
        (
            "SUMPRODUCT(MONTH(B1:B3+46000))",
            "SUMPRODUCT(MONTH(B1:B3+46000))",
        ),
        (
            "MATCH(1,INDEX((A1:A3>0)*1,0),0)",
            "MATCH(1,INDEX((A1:A3>0)*1,0),0)",
        ),
        ("LOOKUP(2,1/(A1:A3>0),B1:B3)", "LOOKUP(2,1/(A1:A3>0),B1:B3)"),
    ]);
}

#[test]
fn a_computed_argument_of_the_functions_like_sum_takes_one_cell() {
    check_shown_by_excel(&[
        ("AND(ABS(A1:A3)>0)", "AND(ABS(@A1:A3)>0)"),
        ("OR(A1:A3>1)", "OR(@A1:A3>1)"),
        ("XOR(A1:A3>0)", "XOR(@A1:A3>0)"),
        ("COUNT(ABS(A1:A3))", "COUNT(ABS(@A1:A3))"),
        ("SMALL(ABS(A1:A3),1)", "SMALL(ABS(@A1:A3),1)"),
        ("PERCENTILE(ABS(A1:A3),0.5)", "PERCENTILE(ABS(@A1:A3),0.5)"),
        ("MEDIAN(ABS(A1:A3))", "MEDIAN(ABS(@A1:A3))"),
        ("STDEV(ABS(A1:A3))", "STDEV(ABS(@A1:A3))"),
        ("PRODUCT(ABS(A1:A3))", "PRODUCT(ABS(@A1:A3))"),
        ("SKEW(ABS(A1:A3))", "SKEW(ABS(@A1:A3))"),
        ("SKEW.P(ABS(A1:A3))", "SKEW.P(ABS(@A1:A3))"),
        ("CONCAT(ABS(A1:A3))", "CONCAT(ABS(@A1:A3))"),
        (
            "TEXTJOIN(\",\",TRUE,ABS(A1:A3))",
            "TEXTJOIN(\",\",TRUE,ABS(@A1:A3))",
        ),
        ("NPV(0.1,ABS(A1:A3))", "NPV(0.1,ABS(@A1:A3))"),
    ]);
}

#[test]
fn frequency_and_the_newer_statistical_names_take_whole_arrays() {
    check_shown_by_excel(&[
        (
            "COVARIANCE.S(ABS(A1:A3),C1:C3)",
            "COVARIANCE.S(ABS(A1:A3),C1:C3)",
        ),
        (
            "COVARIANCE.P(ABS(A1:A3),C1:C3)",
            "COVARIANCE.P(ABS(A1:A3),C1:C3)",
        ),
        ("SUM(MODE.MULT(ABS(C1:C3)))", "SUM(MODE.MULT(ABS(C1:C3)))"),
        (
            "SUM(FREQUENCY(A1:A3,ABS(C1:C3)))",
            "SUM(FREQUENCY(A1:A3,ABS(C1:C3)))",
        ),
    ]);
}

#[test]
fn iferror_and_ifna_give_a_whole_range_instead_of_an_error() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(IFERROR(A1:A3,B1:B3))",
            "SUMPRODUCT(IFERROR(@A1:A3,B1:B3))",
        ),
        (
            "SUMPRODUCT(IFERROR(1/0,ABS(A1:A3)))",
            "SUMPRODUCT(IFERROR(1/0,ABS(@A1:A3)))",
        ),
    ]);
}

#[test]
fn ifs_and_switch_take_one_cell_to_decide_and_give_a_whole_range() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(IFS(A1:A3>0,B1:B3,TRUE,0))",
            "SUMPRODUCT(IFS(@A1:A3>0,B1:B3,TRUE,0))",
        ),
        ("SUM(IFS($A$1=-1,B1:B3))", "SUM(IFS($A$1=-1,B1:B3))"),
        (
            "SUMPRODUCT(SWITCH(C1:C3,1,B1:B3,0))",
            "SUMPRODUCT(SWITCH(@C1:C3,1,B1:B3,0))",
        ),
        ("SUM(SWITCH(1,1,B1:B3))", "SUM(SWITCH(1,1,B1:B3))"),
        ("SUM(IF(A1:A3>0,B1:B3))", "SUM(IF(@A1:A3>0,B1:B3))"),
        ("SUM(IF(A1:A3>0,B1:B3,0))", "SUM(IF(@A1:A3>0,B1:B3,0))"),
    ]);
}

#[test]
fn a_table_lookup_looks_for_one_value_inside_an_array_argument() {
    check_shown_by_excel(&[(
        "SUMPRODUCT(VLOOKUP(A1:A3,A1:B3,2,FALSE))",
        "SUMPRODUCT(VLOOKUP(@A1:A3,A1:B3,2,FALSE))",
    )]);
}

// Excel answered for ROW(A1:A3) as the position; the range is read in the same place.
#[test]
fn index_takes_one_position_inside_an_array_argument() {
    check_shown_by_excel(&[
        (
            "SUMPRODUCT(INDEX(A1:A9,ABS(C1:C3)))",
            "SUMPRODUCT(INDEX(A1:A9,ABS(@C1:C3)))",
        ),
        (
            "SUMPRODUCT(INDEX(ABS(A1:B9),C1:C3,D1:D3))",
            "SUMPRODUCT(INDEX(ABS(A1:B9),@C1:C3,@D1:D3))",
        ),
    ]);
    check(&[(
        "SUMPRODUCT(INDEX(A1:A9,_xlfn.SINGLE(C1:C3)))",
        "SUMPRODUCT(INDEX(A1:A9,@C1:C3))",
        "SUMPRODUCT(INDEX(A1:A9,C1:C3))",
    )]);
}

#[test]
fn the_holidays_of_workday_and_networkdays_are_whole() {
    check_shown_by_excel(&[
        ("WORKDAY(46000,5,C1:C3)", "WORKDAY(46000,5,C1:C3)"),
        (
            "NETWORKDAYS(46000,46010,C1:C3)",
            "NETWORKDAYS(46000,46010,C1:C3)",
        ),
    ]);
}

#[test]
fn n_and_t_take_the_whole_range_and_one_cell_of_a_computed_one() {
    check_shown_by_excel(&[
        ("T(A1:A3)", "T(A1:A3)"),
        ("N(A1:A3)", "N(A1:A3)"),
        ("SUM(N(A1:A3))", "SUM(N(A1:A3))"),
        ("SUM(N(A1:A3*1))", "SUM(N(@A1:A3*1))"),
        ("SUMPRODUCT(N(A1:A3*1))", "SUMPRODUCT(N(A1:A3*1))"),
    ]);
}

#[test]
fn type_takes_one_cell() {
    check_shown_by_excel(&[("TYPE(A1:A3)", "TYPE(@A1:A3)")]);
}

#[test]
fn a_criterion_takes_one_cell() {
    check_shown_by_excel(&[
        ("COUNTIF(A1:A3,A1:A3)", "COUNTIF(A1:A3,@A1:A3)"),
        ("SUM(COUNTIF(A1:A3,A1:A3))", "SUM(COUNTIF(A1:A3,@A1:A3))"),
        (
            "SUM(SUMIF(A1:A3,A1:A3,B1:B3))",
            "SUM(SUMIF(A1:A3,@A1:A3,B1:B3))",
        ),
    ]);
}

#[test]
fn the_arrays_of_xlookup_and_filter_are_whole() {
    check_shown_by_excel(&[
        (
            "XLOOKUP(2,ABS(A1:A3),B1:B3)",
            "@XLOOKUP(2,ABS(A1:A3),B1:B3)",
        ),
        ("FILTER(B1:B3,A1:A3>0)", "@FILTER(B1:B3,A1:A3>0)"),
    ]);
}

#[test]
fn a_position_in_the_range_if_picks_over_a_constant_gives_one_value() {
    check_shown_by_excel(&[(
        "INDEX(IF(A1:A3>0,B1:B3,0),2)",
        "INDEX(IF(@A1:A3>0,B1:B3,0),2)",
    )]);
}

#[test]
fn arguments_under_an_explicit_intersection_are_intersected() {
    check(&[(
        "SUM(_xlfn.SINGLE(INDEX(A1:B3,ABS(C1:C3))))",
        "SUM(@INDEX(A1:B3,ABS(@C1:C3)))",
        "SUM(_xlfn.SINGLE(INDEX(A1:B3,ABS(C1:C3))))",
    )]);
}

#[test]
fn cell_takes_a_reference() {
    check(&[(
        "CELL(\"address\",A1:A3)",
        "CELL(\"address\",A1:A3)",
        "CELL(\"address\",A1:A3)",
    )]);
}

// A name the workbook does not define may be a range once it is defined, a LET variable has the
// value LET gives it.
#[test]
fn an_unknown_name_is_intersected_but_not_a_let_variable() {
    check(&[
        ("rates", "@rates", "rates"),
        ("ABS(rates)+1", "ABS(@rates)+1", "ABS(rates)+1"),
        ("SUM(rates)", "SUM(rates)", "SUM(rates)"),
        (
            "SUMPRODUCT(ABS(rates))",
            "SUMPRODUCT(ABS(rates))",
            "SUMPRODUCT(ABS(rates))",
        ),
        (
            "_xlfn.LET(_xlpm.x,A1,ABS(_xlpm.x)+_xlpm.x)",
            "LET(x,A1,ABS(x)+x)",
            "_xlfn.LET(_xlpm.x,A1,ABS(_xlpm.x)+_xlpm.x)",
        ),
    ]);
}

// The export drops an operator exactly where the import adds it: inside an array argument it
// depends on what the function around it takes.
#[test]
fn an_array_argument_is_intersected_as_the_import_does() {
    check(&[
        ("N(A1:A3*1)", "N(@A1:A3*1)", "N(A1:A3*1)"),
        ("T(A1:A3&\"\")", "T(@A1:A3&\"\")", "T(A1:A3&\"\")"),
        ("ABS(N(A1:A3*1))", "ABS(N(@A1:A3*1))", "ABS(N(A1:A3*1))"),
        (
            "ABS(-A1:A3+B1:B3)",
            "ABS(-@A1:A3+@B1:B3)",
            "ABS(-A1:A3+B1:B3)",
        ),
        ("SUM(N(A1:A3*1))", "SUM(N(@A1:A3*1))", "SUM(N(A1:A3*1))"),
        (
            "SUM(N(_xlfn.SINGLE(A1:A3)*1))",
            "SUM(N(@A1:A3*1))",
            "SUM(N(A1:A3*1))",
        ),
        (
            "SUMPRODUCT(ABS(_xlfn.SINGLE(A1:A3)*1))",
            "SUMPRODUCT(ABS(@A1:A3*1))",
            "SUMPRODUCT(ABS(_xlfn.SINGLE(A1:A3)*1))",
        ),
        ("SUM(ABS(A1:A3))", "SUM(ABS(@A1:A3))", "SUM(ABS(A1:A3))"),
        (
            "N(_xlfn.SINGLE(A1:A3))",
            "N(@A1:A3)",
            "N(_xlfn.SINGLE(A1:A3))",
        ),
    ]);
}

// The signature of LARGE has two arguments: a file with more must not stop the import.
#[test]
fn a_function_with_too_many_arguments_is_imported() {
    check(&[(
        "LARGE(A1:A3,1,B1:B3)",
        "LARGE(A1:A3,1,B1:B3)",
        "LARGE(A1:A3,1,B1:B3)",
    )]);
}

// ROW and COLUMN give an array of what they number, kept whole only in an array argument.
#[test]
fn the_rows_of_a_reference_are_whole_only_in_an_array_argument() {
    check(&[
        ("ROW(A1:A3)", "@ROW(A1:A3)", "ROW(A1:A3)"),
        ("ROW(A1:C1)", "ROW(A1:C1)", "ROW(A1:C1)"),
        ("SUM(ROW(1:3))", "SUM(@ROW(1:3))", "SUM(ROW(1:3))"),
        (
            "SUM(COLUMN(A1:C1)*2)",
            "SUM(@COLUMN(A1:C1)*2)",
            "SUM(COLUMN(A1:C1)*2)",
        ),
        (
            "SUM(LARGE(A1:A9,ROW(1:3)))",
            "SUM(LARGE(A1:A9,@ROW(1:3)))",
            "SUM(LARGE(A1:A9,ROW(1:3)))",
        ),
        (
            "SUMPRODUCT(LARGE(A1:A9,ROW(1:3)))",
            "SUMPRODUCT(LARGE(A1:A9,ROW(1:3)))",
            "SUMPRODUCT(LARGE(A1:A9,ROW(1:3)))",
        ),
        (
            "SUMPRODUCT(MAX((A1:A3>1)*ROW(A1:A3)))",
            "SUMPRODUCT(MAX((A1:A3>1)*ROW(A1:A3)))",
            "SUMPRODUCT(MAX((A1:A3>1)*ROW(A1:A3)))",
        ),
        (
            "SUMPRODUCT(ROW(A1:A3)*_xlfn.SINGLE(ROW(A1:A3)))",
            "SUMPRODUCT(ROW(A1:A3)*@ROW(A1:A3))",
            "SUMPRODUCT(ROW(A1:A3)*_xlfn.SINGLE(ROW(A1:A3)))",
        ),
        (
            "SUM(CHOOSE(1,ROW(A5:A7)))",
            "SUM(CHOOSE(1,@ROW(A5:A7)))",
            "SUM(CHOOSE(1,ROW(A5:A7)))",
        ),
    ]);
}

// Inside SUMPRODUCT Excel takes one row for a position of INDEX and for the index and the values
// of CHOOSE, and all of them for the arguments of any other function here.
#[test]
fn the_rows_a_function_takes_in_an_array_argument() {
    let array_text = |formula: &str| format!("SUMPRODUCT(LEN({formula}))");
    for (formula, shown) in [
        ("INDEX(B1:B9,ROW(1:3))", "INDEX(B1:B9,@ROW(1:3))"),
        (
            "INDEX(B1:B9,N(IF(1,ROW(1:3))))",
            "INDEX(B1:B9,N(IF(1,@ROW(1:3))))",
        ),
        ("CHOOSE(ROW(1:2),10,20)", "CHOOSE(@ROW(1:2),10,20)"),
        ("CHOOSE(1,ROW(A5:A7))", "CHOOSE(1,@ROW(A5:A7))"),
        ("INDEX(ROW(1:3),2)", "INDEX(ROW(1:3),2)"),
        ("MAX(ROW(A1:A3))", "MAX(ROW(A1:A3))"),
        ("MOD(ROW(A1:A9),2)", "MOD(ROW(A1:A9),2)"),
        ("DATE(2024,ROW(1:3),1)", "DATE(2024,ROW(1:3),1)"),
        ("MID(E1,ROW(1:6),1)", "MID(E1,ROW(1:6),1)"),
        (
            "SUBTOTAL(103,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))",
            "SUBTOTAL(103,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))",
        ),
        ("INDIRECT(\"A\"&ROW(1:3))", "INDIRECT(\"A\"&ROW(1:3))"),
    ] {
        let formula = array_text(formula);
        let shown = array_text(shown);
        check(&[(formula.as_str(), shown.as_str(), formula.as_str())]);
    }
}

// What Excel shows of a plain formula it saved while the name pointed at one cell, once the name
// points at a range. A variable takes an `@` only when it may hold a range.
#[test]
fn a_let_keeps_a_range_whole_and_takes_one_cell_of_it_to_compute() {
    let excel = [
        ("_xlfn.LET(_xlpm.x,Start,_xlpm.x)", "@LET(x,Start,x)"),
        ("_xlfn.LET(_xlpm.x,Start,_xlpm.x*2)", "LET(x,Start,@x*2)"),
        ("_xlfn.LET(_xlpm.x,1,_xlpm.x+Start)", "LET(x,1,x+@Start)"),
        (
            "_xlfn.LET(_xlpm.x,Start,ABS(_xlpm.x))",
            "LET(x,Start,ABS(@x))",
        ),
        ("_xlfn.LET(_xlpm.x,Start*2,_xlpm.x)", "LET(x,@Start*2,x)"),
        (
            "_xlfn.LET(_xlpm.x,Start*2,SUM(_xlpm.x))",
            "LET(x,@Start*2,SUM(x))",
        ),
        (
            "_xlfn.LET(_xlpm.x,ABS(Start),SUM(_xlpm.x))",
            "LET(x,ABS(@Start),SUM(x))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,SUM(_xlpm.x))",
            "LET(x,Start,SUM(x))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,SUM(_xlpm.x*2))",
            "LET(x,Start,SUM(@x*2))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,SUMPRODUCT(_xlpm.x*2))",
            "LET(x,Start,SUMPRODUCT(x*2))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,IF(_xlpm.x>15,1,0))",
            "LET(x,Start,IF(@x>15,1,0))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,_xlfn.LET(_xlpm.y,_xlpm.x,_xlpm.y*2))",
            "LET(x,Start,LET(y,x,@y*2))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,_xlpm.y,_xlpm.x*2,_xlpm.y+1)",
            "LET(x,Start,y,@x*2,y+1)",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,INDEX(_xlpm.x,2))",
            "LET(x,Start,INDEX(x,2))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,ROWS(_xlpm.x))",
            "LET(x,Start,ROWS(x))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,COUNTIFS(A1:A3,_xlpm.x))",
            "LET(x,Start,COUNTIFS(A1:A3,@x))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,IF(TRUE,_xlpm.x))",
            "@LET(x,Start,IF(TRUE,x))",
        ),
        (
            "SUM(_xlfn.LET(_xlpm.x,Start,_xlpm.x))",
            "SUM(LET(x,Start,x))",
        ),
        (
            "SUM(_xlfn.LET(_xlpm.x,Start,_xlpm.x*2))",
            "SUM(LET(x,Start,@x*2))",
        ),
        ("_xlfn.LET(_xlpm.x,Start,-_xlpm.x)", "LET(x,Start,-@x)"),
        ("1+_xlfn.LET(_xlpm.x,Start,_xlpm.x)", "1+@LET(x,Start,x)"),
        (
            "_xlfn.LET(_xlpm.x,Start,\"a\"&_xlpm.x)",
            "LET(x,Start,\"a\"&@x)",
        ),
        (
            "_xlfn.LET(_xlpm.x,A1:A3,_xlpm.y,Start,SUM(_xlpm.x)+_xlpm.y)",
            "LET(x,A1:A3,y,Start,SUM(x)+@y)",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,SUM(ABS(_xlpm.x)))",
            "LET(x,Start,SUM(ABS(@x)))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,MAX(_xlpm.x,Start))",
            "LET(x,Start,MAX(x,Start))",
        ),
        ("_xlfn.LET(_xlpm.x,Start,(_xlpm.x))", "@LET(x,Start,(x))"),
        (
            "_xlfn.LET(_xlpm.x,Start,_xlpm.y,_xlpm.x,SUM(_xlpm.y))",
            "LET(x,Start,y,x,SUM(y))",
        ),
        (
            "_xlfn.LET(_xlpm.x,OFFSET(A1,0,0,3,1),_xlpm.x*2)",
            "LET(x,OFFSET(A1,0,0,3,1),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,INDEX(A1:A3,0),_xlpm.x*2)",
            "LET(x,INDEX(A1:A3,0),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,INDEX(A1:A3,2),_xlpm.x*2)",
            "LET(x,INDEX(A1:A3,2),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,INDEX(A1:B3,2),_xlpm.x*2)",
            "LET(x,INDEX(A1:B3,2),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,INDEX(A1:B3,2,0),_xlpm.x*2)",
            "LET(x,INDEX(A1:B3,2,0),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,INDEX(Start,A2/20),_xlpm.x*2)",
            "LET(x,INDEX(Start,A2/20),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,_xlfn.XLOOKUP(20,A1:A3,A1:A3),_xlpm.x*2)",
            "LET(x,XLOOKUP(20,A1:A3,A1:A3),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,_xlfn.XLOOKUP(20,A1:A3,A1:B3),_xlpm.x*2)",
            "LET(x,XLOOKUP(20,A1:A3,A1:B3),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,_xlfn.UNIQUE(A1:A3),_xlpm.x*2)",
            "LET(x,UNIQUE(A1:A3),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,_xlfn.SEQUENCE(3),_xlpm.x*2)",
            "LET(x,SEQUENCE(3),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,SUM(Start),_xlpm.x*2)",
            "LET(x,SUM(Start),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,AVERAGE(Start),_xlpm.x*2)",
            "LET(x,AVERAGE(Start),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,COUNT(Start),_xlpm.x*2)",
            "LET(x,COUNT(Start),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,IF(TRUE,Start),_xlpm.x*2)",
            "LET(x,IF(TRUE,Start),@x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,ROW(A1:A3),_xlpm.x*2)",
            "LET(x,@ROW(A1:A3),x*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,{1,2,3},SUM(_xlpm.x*2))",
            "LET(x,{1,2,3},SUM(@x*2))",
        ),
        (
            "SUMPRODUCT(_xlfn.LET(_xlpm.x,Start,_xlpm.x*2))",
            "SUMPRODUCT(LET(x,Start,@x*2))",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,_xlpm.y,_xlfn.LET(_xlpm.z,_xlpm.x,_xlpm.z),_xlpm.y*2)",
            "LET(x,Start,y,LET(z,x,z),@y*2)",
        ),
        (
            "_xlfn.LET(_xlpm.x,Start,IFERROR(_xlpm.x,0))",
            "LET(x,Start,IFERROR(@x,0))",
        ),
        ("_xlfn.LET(_xlpm.x,1,_xlpm.x*2)", "LET(x,1,x*2)"),
        (
            "_xlfn.LET(_xlpm.x,A1,_xlpm.y,_xlpm.x,_xlpm.y*2)",
            "LET(x,A1,y,x,y*2)",
        ),
    ];
    let cases = excel.map(|(file, shown)| (file, shown, file));
    check_with_names(&[("Start", "Sheet1!$A$1:$A$3")], &cases);
}
