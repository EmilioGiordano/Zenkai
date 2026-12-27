#![allow(clippy::unwrap_used)]

use std::mem::size_of;

use crate::calc_result::CalcResult;
use crate::expressions::parser::ArrayNode;
use crate::expressions::token::Error;
use crate::expressions::types::CellReferenceIndex;
use crate::test::util::new_empty_model;

type Array = Vec<Vec<ArrayNode>>;

// With the 16 bytes that the allocator adds to a row and to a text.
const ROW: usize = size_of::<Vec<ArrayNode>>() + 16;
const TEXT: usize = size_of::<ArrayNode>() + 16;
const NUMBER: usize = size_of::<ArrayNode>();

const fn numbers(rows: usize, columns: usize) -> usize {
    rows * (ROW + columns * NUMBER)
}

// An expression, what its array takes with the arrays it is made from, and the same one with an
// array a little larger.
type Case = (&'static str, usize, &'static str);

fn array_of(expression: &str, limit: Option<usize>) -> Result<Array, Error> {
    let mut model = new_empty_model();
    if let Some(limit) = limit {
        model.max_array_bytes = limit;
    }
    match model.evaluate_formula_value(expression, 0).unwrap() {
        CalcResult::Array(array) => Ok(array),
        CalcResult::Error { error, .. } => Err(error),
        _ => panic!("{expression} gives no array"),
    }
}

fn check(cases: &[Case]) {
    for (fits, bytes, larger) in cases {
        let array = array_of(fits, None).unwrap();
        assert!(array_of(larger, None).is_ok(), "{larger}");
        assert!(array_of(fits, Some(*bytes)) == Ok(array), "{fits}");
        for (expression, limit) in [(fits, bytes - 1), (larger, *bytes)] {
            let refused = array_of(expression, Some(limit)).err();
            assert_eq!(refused, Some(Error::VALUE), "{expression} within {limit}");
        }
    }
}

#[test]
fn an_operator_builds_no_more_than_an_array_may_take() {
    let three_by_two = numbers(3, 1) + numbers(1, 2) + numbers(3, 2);
    check(&[
        ("{1;2;3}+{1,2}", three_by_two, "{1;2;3;4}+{1,2}"),
        ("{1;2;3}+{1,2}", three_by_two, "{1;2;3}+{1,2,3}"),
        ("{1,2}/{1;0;3}", three_by_two, "{1,2,3}/{1;0;3}"),
        ("{1;2;3}^{1,2}", three_by_two, "{1;2;3;4}^{1,2}"),
        ("{1;2;3}={1,2}", three_by_two, "{1;2;3;4}={1,2}"),
        ("{1,2}<{1;2;3}", three_by_two, "{1,2,3}<{1;2;3}"),
    ]);
}

#[test]
fn a_function_that_broadcasts_builds_no_more_than_an_array_may_take() {
    let three_by_two = numbers(3, 1) + numbers(1, 2) + numbers(3, 2);
    let three_texts = numbers(3, 1) + 3 * (ROW + TEXT + 2);
    check(&[
        (
            "IF({TRUE;FALSE;TRUE},{1,2},0)",
            three_by_two,
            "IF({TRUE;FALSE;TRUE;TRUE},{1,2},0)",
        ),
        ("IF({1;1;1},\"ab\",0)", three_texts, "IF({1;1;1},\"abc\",0)"),
        (
            "IFERROR({1;#N/A;3},{7,8})",
            three_by_two,
            "IFERROR({1;#N/A;3},{7,8,9})",
        ),
        (
            "IFNA({#N/A;#N/A;#N/A},\"ab\")",
            three_texts,
            "IFNA({#N/A;#N/A;#N/A},\"abc\")",
        ),
        (
            "DATE(2020,{1;2;3},{1,2})",
            three_by_two,
            "DATE(2020,{1;2;3},{1,2,3})",
        ),
        (
            "MMULT({1;2;3},{1,2})",
            three_by_two,
            "MMULT({1;2;3;4},{1,2})",
        ),
        (
            "CHOOSE({1;1;1},\"ab\")",
            three_texts,
            "CHOOSE({1;1;1},\"abc\")",
        ),
    ]);
}

#[test]
fn a_function_that_shapes_an_array_builds_no_more_than_one_may_take() {
    let column = 3 * (ROW + NUMBER);
    let two_by_two = 2 * (ROW + 2 * NUMBER);
    let two_by_three = 2 * (ROW + 3 * NUMBER);
    let three_by_two = 3 * (ROW + 2 * NUMBER);
    check(&[
        (
            "EXPAND({1,2},3,2,0)",
            numbers(1, 2) + three_by_two,
            "EXPAND({1,2},4,2,0)",
        ),
        (
            "EXPAND({1,2},3)",
            numbers(1, 2) + three_by_two,
            "EXPAND({1,2},3,3)",
        ),
        (
            "EXPAND(1,3,1,\"ab\")",
            column + 2 * 18,
            "EXPAND(1,3,1,\"abc\")",
        ),
        (
            "WRAPROWS({1,2,3},2,0)",
            numbers(1, 3) + two_by_two,
            "WRAPROWS({1,2,3,4,5},2,0)",
        ),
        (
            "WRAPCOLS({1,2,3},2,0)",
            numbers(1, 3) + two_by_two,
            "WRAPCOLS({1,2,3,4,5},2,0)",
        ),
        (
            "WRAPROWS({1,2,3},2,\"ab\")",
            numbers(1, 3) + two_by_two + 18,
            "WRAPROWS({1,2,3},2,\"abc\")",
        ),
        (
            "WRAPCOLS({1,2,3},2,\"ab\")",
            numbers(1, 3) + two_by_two + 18,
            "WRAPCOLS({1,2,3},2,\"abc\")",
        ),
        (
            "HSTACK({1;2},{3;4})",
            2 * numbers(2, 1) + two_by_two,
            "HSTACK({1;2},{3;4},{5;6})",
        ),
        (
            "HSTACK({1;2},3)",
            numbers(2, 1) + two_by_two,
            "HSTACK({1;2},{3,4})",
        ),
        (
            "HSTACK(\"ab\",\"cd\")",
            ROW + 2 * (TEXT + 2),
            "HSTACK(\"ab\",\"cde\")",
        ),
        (
            "VSTACK({1,2},{3,4})",
            two_by_two,
            "VSTACK({1,2},{3,4},{5,6})",
        ),
        ("VSTACK({1,2},3)", two_by_two, "VSTACK({1,2,3},4)"),
        (
            "VSTACK(\"ab\",\"cd\")",
            2 * (ROW + TEXT + 2),
            "VSTACK(\"ab\",\"cde\")",
        ),
        (
            "CHOOSECOLS({1,2;3,4},1,1,2)",
            numbers(2, 2) + two_by_three,
            "CHOOSECOLS({1,2;3,4},1,1,2,2)",
        ),
        (
            "CHOOSEROWS({1,2;3,4},1,1,2)",
            numbers(2, 2) + three_by_two,
            "CHOOSEROWS({1,2;3,4},1,1,2,2)",
        ),
        (
            "CHOOSECOLS({\"ab\",\"abc\"},1,1)",
            ROW + 2 * TEXT + 5 + ROW + 2 * (TEXT + 2),
            "CHOOSECOLS({\"ab\",\"abc\"},1,2)",
        ),
        (
            "CHOOSEROWS({\"ab\";\"abc\"},1,1)",
            2 * (ROW + TEXT) + 5 + 2 * (ROW + TEXT + 2),
            "CHOOSEROWS({\"ab\";\"abc\"},1,2)",
        ),
        ("TOCOL({1,2,3})", numbers(1, 3) + column, "TOCOL({1,2,3,4})"),
        (
            "TRANSPOSE({1,2,3})",
            numbers(1, 3) + column,
            "TRANSPOSE({1,2,3,4})",
        ),
    ]);
}

#[test]
fn a_text_function_builds_no_more_than_an_array_may_take() {
    check(&[
        (
            "TEXTSPLIT(\"a,b;c\",\",\",\";\")",
            2 * (ROW + 2 * NUMBER) + 3 * 17,
            "TEXTSPLIT(\"a,b,c;d\",\",\",\";\")",
        ),
        (
            "TEXTSPLIT(\"a,b;c\",\",\",\";\",FALSE,0,\"xy\")",
            2 * (ROW + 2 * NUMBER) + 3 * 17 + 18,
            "TEXTSPLIT(\"a,b;c\",\",\",\";\",FALSE,0,\"xyz\")",
        ),
        (
            "TEXT({1;2;3},\"00\")",
            numbers(3, 1) + 3 * (ROW + TEXT + 2),
            "TEXT({1;2;3},\"000\")",
        ),
        (
            "UPPER({\"ab\";\"cd\"})",
            2 * 2 * (ROW + TEXT + 2),
            "UPPER({\"ab\";\"cde\"})",
        ),
    ]);
}

#[test]
fn a_function_that_calls_a_lambda_builds_no_more_than_an_array_may_take() {
    let texts = 2 * (ROW + TEXT) + 1 + 2;
    check(&[
        (
            "MAP({1;2},LAMBDA(x,REPT(\"a\",x)))",
            numbers(2, 1) + texts,
            "MAP({1;3},LAMBDA(x,REPT(\"a\",x)))",
        ),
        (
            "BYROW({1;2},LAMBDA(r,REPT(\"a\",100*SUM(r))))",
            numbers(2, 1) + 2 * (ROW + TEXT) + 100 + 200,
            "BYROW({1;3},LAMBDA(r,REPT(\"a\",100*SUM(r))))",
        ),
        (
            "BYCOL({1,2},LAMBDA(c,REPT(\"a\",100*SUM(c))))",
            numbers(1, 2) + ROW + 2 * TEXT + 100 + 200,
            "BYCOL({1,3},LAMBDA(c,REPT(\"a\",100*SUM(c))))",
        ),
        (
            "MAKEARRAY(2,1,LAMBDA(r,c,REPT(\"a\",r)))",
            texts,
            "MAKEARRAY(2,1,LAMBDA(r,c,REPT(\"a\",r+1)))",
        ),
        (
            "SCAN(\"\",{\"a\";\"b\"},LAMBDA(all,x,all&x))",
            2 * (ROW + TEXT + 1) + texts,
            "SCAN(\"\",{\"a\";\"bc\"},LAMBDA(all,x,all&x))",
        ),
        (
            "SCAN({\"a\";\"b\"},LAMBDA(all,x,all&x))",
            2 * (ROW + TEXT + 1) + texts,
            "SCAN({\"aa\";\"b\"},LAMBDA(all,x,all&x))",
        ),
    ]);
}

// Memory reserved past the elements would be held and not counted.
#[test]
fn an_array_reserves_what_its_elements_take() {
    let is_exact = |array: &Array| {
        array.capacity() == array.len() && array.iter().all(|row| row.capacity() == row.len())
    };
    for expression in [
        "{1;2;3}+1",
        "1+{1;2;3}",
        "{1;2;3}+{1,2}",
        "{1;2;3}={1,2}",
        "SIN({1;2;3})",
        "A1:A3+0",
        "+A1:A3",
        "IF({1;0;1},2,3)",
        "HSTACK({1;2;3},{4;5;6})",
        "VSTACK({1,2,3},4)",
        "EXPAND(1,3,3)",
        "WRAPROWS({1,2,3},2)",
        "WRAPCOLS({1,2,3},2)",
        "TEXTSPLIT(\"a,b,c;d\",\",\",\";\")",
        "FORMULATEXT(B1:B3)",
        "TAKE({1;2;3;4;5;6;7;8},1)",
        "DROP({1;2;3;4;5;6;7;8},6)",
        "UNIQUE({1;1;1;1;1;1;1;2})",
        "FILTER({1;2;3;4;5;6;7;8},{1;0;0;0;0;0;0;1})",
    ] {
        let array = array_of(expression, None).unwrap();
        assert!(is_exact(&array), "{expression}");
    }
    let cell = |row| CellReferenceIndex {
        sheet: 0,
        row,
        column: 1,
    };
    let array = new_empty_model().evaluate_range(cell(1), cell(3), cell(9));
    assert!(array.is_ok_and(|array| is_exact(&array)));
}

#[test]
fn a_size_no_array_can_have_is_an_error() {
    for expression in [
        "EXPAND(1,1E+18)",
        "EXPAND(1,1,1E+18)",
        "EXPAND(1,1048576,1E+18)",
        "EXPAND(1,1E+18,1E+18)",
        "EXPAND(1,1E+300,1E+300)",
        "WRAPROWS({1,2},1E+18)",
        "WRAPCOLS({1,2},1E+18)",
    ] {
        assert_eq!(
            array_of(expression, None),
            Err(Error::VALUE),
            "{expression}"
        );
    }
}

#[test]
fn the_error_of_an_array_too_large_can_be_handled() {
    let mut model = new_empty_model();
    model.max_array_bytes = ROW + 2 * NUMBER;
    model._set("A1", "=IFERROR(SUM({1;2;3}+{1,2}),7)");
    model._set("A2", "=SUM(HSTACK(1,2))");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "7");
    assert_eq!(model._get_text("A2"), "3");
}

// Past the million elements that SEQUENCE may give and past the rows of a sheet, which are no
// limit of these arrays.
#[test]
fn a_large_array_within_the_limit_gives_its_value() {
    let mut model = new_empty_model();
    for (cell, value) in [
        ("A1", "1"),
        ("A200000", "2"),
        ("E1", "1"),
        ("F1", "2"),
        ("B1", "5"),
        ("B200000", "7"),
    ] {
        model._set(cell, value);
    }
    model._set("P1", "=SUM((A1:A200000=E1:N1)*B1:B200000)");
    model._set("P2", "=SUM(EXPAND(1,1048577,1,1))");
    model.evaluate();
    assert_eq!(model._get_text("P1"), "12");
    assert_eq!(model._get_text("P2"), "1048577");
}

// Blanks in different rows, so what a function gives depends on the order of the cells and on
// each blank keeping its place.
const REFERENCED: &[(&str, &[&str])] = &[
    ("A", &["1", "2", "", "2", "5", "6"]),
    ("B", &["2", "3", "9", "", "4", "7"]),
    ("D", &["1", "2", "4", "5", "7", "8"]),
    ("E", &["3", "6", "9", "", "", ""]),
];

fn text_over_cells(expression: &str, limit: Option<usize>) -> String {
    let mut model = new_empty_model();
    if let Some(limit) = limit {
        model.max_array_bytes = limit;
    }
    for (column, values) in REFERENCED {
        for (row, value) in (1..).zip(*values) {
            model._set(&format!("{column}{row}"), value);
        }
    }
    model._set("H1", &format!("={expression}"));
    model.evaluate();
    model._get_text("H1")
}

fn check_over_cells(cases: &[Case]) {
    for (fits, bytes, larger) in cases {
        let value = text_over_cells(fits, None);
        assert!(!value.starts_with('#'), "{fits} gives {value}");
        assert_eq!(text_over_cells(fits, Some(*bytes)), value, "{fits}");
        let other = text_over_cells(larger, None);
        assert!(!other.starts_with('#'), "{larger} gives {other}");
        for (expression, limit) in [(fits, bytes - 1), (larger, *bytes)] {
            let refused = text_over_cells(expression, Some(limit));
            assert_eq!(refused, "#VALUE!", "{expression} within {limit}");
        }
    }
}

#[test]
fn values_read_by_position_take_no_more_than_an_array_may() {
    let both = 2 * (ROW + 5 * size_of::<Option<f64>>());
    check_over_cells(&[
        (
            "COVARIANCE.P(A1:A5,B1:B5)",
            both,
            "COVARIANCE.P(A1:A6,B1:B6)",
        ),
        (
            "COVARIANCE.S(A1:A5,B1:B5)",
            both,
            "COVARIANCE.S(A1:A6,B1:B6)",
        ),
        ("T.TEST(A1:A5,B1:B5,2,2)", both, "T.TEST(A1:A5,B1:B6,2,2)"),
        ("SUMX2MY2(A1:A5,B1:B5)", both, "SUMX2MY2(A1:A6,B1:B6)"),
        ("CORREL(A1:A5,B1:B5)", both, "CORREL(A1:A6,B1:B6)"),
    ]);
}

#[test]
fn the_matrix_of_a_regression_takes_no_more_than_an_array_may() {
    let number = size_of::<f64>();
    let five = 5 * (ROW + number);
    check_over_cells(&[
        ("SUM(LINEST(D1:D5))", 2 * five, "SUM(LINEST(D1:D6))"),
        ("SUM(LOGEST(D1:D5))", 2 * five, "SUM(LOGEST(D1:D6))"),
        ("SUM(TREND(D1:D5))", 2 * five, "SUM(TREND(D1:D6))"),
        ("SUM(GROWTH(D1:D5))", 2 * five, "SUM(GROWTH(D1:D6))"),
        (
            "SUM(LINEST(D1:D5,A1:B5))",
            five + 5 * (ROW + 2 * number),
            "SUM(LINEST(D1:D6,A1:B6))",
        ),
        (
            "SUM(TREND(D1:D2,A1:A2,A1:A5))",
            4 * (ROW + number) + five,
            "SUM(TREND(D1:D2,A1:A2,A1:A6))",
        ),
        // The numbers counted up when no x is given are a row for each y.
        (
            "SUM(TREND(D1:E2))",
            2 * (ROW + 2 * number) + 4 * (ROW + number),
            "SUM(TREND(D1:E3))",
        ),
    ]);
}
