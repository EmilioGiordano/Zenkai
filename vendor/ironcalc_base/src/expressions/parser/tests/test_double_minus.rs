#![allow(clippy::panic)]

use std::collections::HashMap;

use crate::expressions::parser::stringify::{to_excel_array_string, to_excel_string, to_rc_format};
use crate::expressions::parser::tests::utils::{new_parser, to_english_localized_string};
use crate::expressions::parser::{Node, Parser};
use crate::expressions::types::CellReferenceRC;

fn parser_at_a1() -> (Parser<'static>, CellReferenceRC) {
    let parser = new_parser(vec!["Sheet1".to_string()], vec![], HashMap::new());
    let at = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    (parser, at)
}

#[test]
fn every_minus_is_written_back() {
    let (mut parser, at) = parser_at_a1();
    for formula in [
        "--A1",
        "-(-A1)",
        "---1",
        "2--1",
        "2---1",
        "-2^2",
        "2^-1",
        "2^--1",
        "2^3%",
        "--A1%",
        "-(-A1%)",
        "--(A1:A3>0)",
        "SUMPRODUCT(--(A1:A3>0),--(B1:B3=\"x\"))",
    ] {
        let node = parser.parse(formula, &at);
        assert_eq!(to_english_localized_string(&node, &at), formula);
        assert_eq!(to_excel_string(&node, &at), formula);
    }
    assert_eq!(to_rc_format(&parser.parse("--1", &at)), "--1");
    assert_eq!(to_rc_format(&parser.parse("+-+-1", &at)), "--1");
}

// A plus is written back where it makes an array of a range, and is dropped before one value.
#[test]
fn a_plus_over_a_range_is_written_back() {
    let (mut parser, at) = parser_at_a1();
    for (formula, written) in [
        ("+A1:A3", "+A1:A3"),
        ("ISODD(+A1:A3)", "ISODD(+A1:A3)"),
        ("N(+(A1:A3))", "N(+(A1:A3))"),
        ("SUM(++A1:A3)", "SUM(+A1:A3)"),
        ("SUM(+(+(+A1:A3)))", "SUM(((+A1:A3)))"),
        ("SUM(+-A1:A3)", "SUM(-A1:A3)"),
        ("SUM(+A1:A3%)", "SUM(A1:A3%)"),
        ("+A1+B1", "A1+B1"),
        ("+SUM(A1:A3)", "SUM(A1:A3)"),
        ("+5", "5"),
    ] {
        let node = parser.parse(formula, &at);
        assert_eq!(to_english_localized_string(&node, &at), written);
        assert_eq!(to_excel_array_string(&node, &at), written);
        let again = parser.parse(written, &at);
        assert_eq!(to_english_localized_string(&again, &at), written);
    }
}

fn nested_minuses(node: &Node) -> usize {
    match node {
        Node::UnaryKind { right, .. } => 1 + nested_minuses(right),
        Node::ParenthesesKind { child } => nested_minuses(child),
        _ => 0,
    }
}

#[test]
fn a_long_run_of_minuses_keeps_its_value_without_nesting() {
    let (mut parser, at) = parser_at_a1();
    for (count, nested) in [(64, 64), (65, 1), (66, 2), (8_000, 2), (8_001, 1)] {
        let node = parser.parse(&format!("{}1", "-".repeat(count)), &at);
        assert_eq!(nested_minuses(&node), nested, "{count}");
    }
    let nested = format!("{}1{}", "---(".repeat(40), ")".repeat(40));
    assert_eq!(nested_minuses(&parser.parse(&nested, &at)), 21 * 3 + 19);
}
