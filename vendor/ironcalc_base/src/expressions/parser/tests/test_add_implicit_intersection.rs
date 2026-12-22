use std::collections::HashMap;

use crate::expressions::{
    parser::{
        stringify::to_excel_string,
        tests::utils::{new_parser, to_english_localized_string},
    },
    types::CellReferenceRC,
};

use crate::expressions::parser::static_analysis::add_implicit_intersection;

#[test]
fn simple_test() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());

    // Reference cell is Sheet1!A1
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let cases = vec![
        ("A1:A10*SUM(A1:A10)", "@A1:A10*SUM(A1:A10)"),
        ("A1:A10", "@A1:A10"),
        // Math and trigonometry functions
        ("SUM(A1:A10)", "SUM(A1:A10)"),
        ("SIN(A1:A10)", "SIN(@A1:A10)"),
        ("COS(A1:A10)", "COS(@A1:A10)"),
        ("TAN(A1:A10)", "TAN(@A1:A10)"),
        ("ASIN(A1:A10)", "ASIN(@A1:A10)"),
        ("ACOS(A1:A10)", "ACOS(@A1:A10)"),
        ("ATAN(A1:A10)", "ATAN(@A1:A10)"),
        ("SINH(A1:A10)", "SINH(@A1:A10)"),
        ("COSH(A1:A10)", "COSH(@A1:A10)"),
        ("TANH(A1:A10)", "TANH(@A1:A10)"),
        ("ASINH(A1:A10)", "ASINH(@A1:A10)"),
        ("ACOSH(A1:A10)", "ACOSH(@A1:A10)"),
        ("ATANH(A1:A10)", "ATANH(@A1:A10)"),
        ("ATAN2(A1:A10,B1:B10)", "ATAN2(@A1:A10,@B1:B10)"),
        ("ATAN2(A1:A10,A1)", "ATAN2(@A1:A10,A1)"),
        ("SQRT(A1:A10)", "SQRT(@A1:A10)"),
        ("SQRTPI(A1:A10)", "SQRTPI(@A1:A10)"),
        ("POWER(A1:A10,A1)", "POWER(@A1:A10,A1)"),
        ("POWER(A1:A10,B1:B10)", "POWER(@A1:A10,@B1:B10)"),
        ("MAX(A1:A10)", "MAX(A1:A10)"),
        ("MIN(A1:A10)", "MIN(A1:A10)"),
        ("ABS(A1:A10)", "ABS(@A1:A10)"),
        // An array computed from a range, in a cell that shows one value and inside an aggregate
        ("ABS(A1:A10*2)", "ABS(@A1:A10*2)"),
        ("ABS(-A1:A10)+1", "ABS(-@A1:A10)+1"),
        ("SQRT(ABS(A1:A10*2))", "SQRT(ABS(@A1:A10*2))"),
        ("SUMPRODUCT(ABS(A1:A10*2))", "SUMPRODUCT(ABS(A1:A10*2))"),
        ("FALSE()", "FALSE()"),
        ("TRUE()", "TRUE()"),
        // Defined names
        ("BADNMAE", "@BADNMAE"),
        // Logical
        ("AND(A1:A10)", "AND(A1:A10)"),
        ("OR(A1:A10)", "OR(A1:A10)"),
        ("NOT(A1:A10)", "NOT(@A1:A10)"),
        ("IF(A1:A10,B1:B10,C1:C10)", "IF(@A1:A10,@B1:B10,@C1:C10)"),
        // Information
        ("ISBLANK(A1:A10)", "ISBLANK(@A1:A10)"),
        ("ISERR(A1:A10)", "ISERR(@A1:A10)"),
        ("ISERROR(A1:A10)", "ISERROR(@A1:A10)"),
        ("ISEVEN(A1:A10)", "ISEVEN(A1:A10)"),
        ("ISLOGICAL(A1:A10)", "ISLOGICAL(@A1:A10)"),
        ("ISNA(A1:A10)", "ISNA(@A1:A10)"),
        ("ISNONTEXT(A1:A10)", "ISNONTEXT(@A1:A10)"),
        ("ISNUMBER(A1:A10)", "ISNUMBER(@A1:A10)"),
        ("ISODD(A1:A10)", "ISODD(A1:A10)"),
        ("ISREF(A1:A10)", "ISREF(A1:A10)"),
        ("ISTEXT(A1:A10)", "ISTEXT(@A1:A10)"),
        // Criteria are single values, the ranges they apply to are not
        ("COUNTIF(A1:A10,B1:B10)", "COUNTIF(A1:A10,@B1:B10)"),
        (
            "COUNTIFS(A1:A10,B1:B10,C1:C10,D1:D10)",
            "COUNTIFS(A1:A10,@B1:B10,C1:C10,@D1:D10)",
        ),
        (
            "SUMIFS(A1:A10,B1:B10,C1:C10)",
            "SUMIFS(A1:A10,B1:B10,@C1:C10)",
        ),
        (
            "SUMIF(A1:A10,B1:B10,C1:C10)",
            "SUMIF(A1:A10,@B1:B10,C1:C10)",
        ),
        (
            "SUM(SUMIF(A1:A10,B1:B10,C1:C10))",
            "SUM(SUMIF(A1:A10,@B1:B10,C1:C10))",
        ),
        // So are the values to look for
        ("MATCH(A1:A10,B1:B10,0)", "MATCH(@A1:A10,B1:B10,0)"),
        (
            "VLOOKUP(A1:A10,B1:C10,2,FALSE)",
            "VLOOKUP(@A1:A10,B1:C10,2,FALSE)",
        ),
        (
            "HLOOKUP(A1:A10,B1:C10,2,FALSE)",
            "HLOOKUP(@A1:A10,B1:C10,2,FALSE)",
        ),
        (
            "LOOKUP(A1:A10,B1:B10,C1:C10)",
            "LOOKUP(@A1:A10,B1:B10,C1:C10)",
        ),
        ("LARGE(A1:A10,B1:B10)", "LARGE(A1:A10,@B1:B10)"),
        ("PRODUCT(A1:A10)", "PRODUCT(A1:A10)"),
        // N and T read the first cell of a range
        ("N(A1:A10)", "N(A1:A10)"),
        ("T(A1:A10)", "T(A1:A10)"),
    ];
    for (formula, expected) in cases {
        let mut t = parser.parse(formula, &cell_reference);
        add_implicit_intersection(&mut t, true);
        let r = to_english_localized_string(&t, &cell_reference);
        assert_eq!(r, expected);
        let excel_formula = to_excel_string(&t, &cell_reference);
        assert_eq!(excel_formula, formula);
    }
}

// A plain formula's import still intersects INDIRECT of one cell, which gives a reference, but
// not INDEX or CELL of one cell, which give the cell's value.
#[test]
fn one_cell_reference_and_information_functions() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let cases = vec![
        ("INDIRECT(\"B2\")", "@INDIRECT(\"B2\")"),
        ("SIN(INDIRECT(\"B2\"))", "SIN(@INDIRECT(\"B2\"))"),
        ("INDIRECT(\"B2\")+1", "@INDIRECT(\"B2\")+1"),
        ("CELL(\"type\",B2)", "CELL(\"type\",B2)"),
        ("INDEX(A1:A10,2)", "INDEX(A1:A10,2)"),
        ("SIN(INDEX(A1:A10,2))", "SIN(INDEX(A1:A10,2))"),
        ("INDEX(A1:C10,2)", "@INDEX(A1:C10,2)"),
        ("INDEX(A1:A10,B1)", "@INDEX(A1:A10,B1)"),
    ];
    for (formula, expected) in cases {
        let mut t = parser.parse(formula, &cell_reference);
        add_implicit_intersection(&mut t, true);
        let r = to_english_localized_string(&t, &cell_reference);
        assert_eq!(r, expected);
        let excel_formula = to_excel_string(&t, &cell_reference);
        assert_eq!(excel_formula, formula);
    }
}

// A name that points at a range is intersected as the range is, whether its reference has `$`
// or not, and one that points at a cell needs nothing.
#[test]
fn names_of_ranges() {
    let names = vec![
        ("Rates".to_string(), None, "Sheet1!$A$1:$A$10".to_string()),
        ("Whole".to_string(), None, "Sheet1!$A:$A".to_string()),
        ("Rate".to_string(), None, "Sheet1!$A$1".to_string()),
        ("Limit".to_string(), None, "0.5".to_string()),
        ("Label".to_string(), None, "\"a:B1\"".to_string()),
    ];
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, names, HashMap::new());
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for (formula, expected) in [
        ("ABS(Rates)", "ABS(@Rates)"),
        ("Rates*2", "@Rates*2"),
        ("LEN(Whole)", "LEN(@Whole)"),
        ("COUNTIF(Rates,Rates)", "COUNTIF(Rates,@Rates)"),
        ("COUNTIFS(Whole,\">=\"&Rate)", "COUNTIFS(Whole,\">=\"&Rate)"),
        ("COUNTIFS(Whole,-Rate)", "COUNTIFS(Whole,-Rate)"),
        (
            "COUNTIFS(Whole,\">=\"&Limit,Whole,Label)",
            "COUNTIFS(Whole,\">=\"&Limit,Whole,Label)",
        ),
        (
            "COUNTIFS(Whole,\">=\"&Rates)",
            "COUNTIFS(Whole,\">=\"&@Rates)",
        ),
        ("SUM(Rates)", "SUM(Rates)"),
        ("ABS(Rate)", "ABS(Rate)"),
    ] {
        let mut t = parser.parse(formula, &cell_reference);
        add_implicit_intersection(&mut t, true);
        assert_eq!(to_english_localized_string(&t, &cell_reference), expected);
        assert_eq!(to_excel_string(&t, &cell_reference), formula);
    }
}
