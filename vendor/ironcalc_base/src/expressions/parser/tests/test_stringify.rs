#![allow(clippy::panic)]

use std::collections::HashMap;

use crate::expressions::parser::stringify::{to_excel_string, to_rc_format};
use crate::expressions::parser::tests::utils::{new_parser, to_english_localized_string};
use crate::expressions::parser::Node;
use crate::expressions::types::CellReferenceRC;

#[test]
fn exp_order() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());

    // Reference cell is Sheet1!A1
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let t = parser.parse("(1 + 2)^3  + 4", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "(1+2)^3+4"
    );

    let t = parser.parse("(C5 + 3)^R4", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "(C5+3)^R4"
    );

    let t = parser.parse("(C5 + 3)^(R4*6)", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "(C5+3)^(R4*6)"
    );

    let t = parser.parse("(C5)^(R4)", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "(C5)^(R4)"
    );

    let t = parser.parse("(5)^(4)", &cell_reference);
    assert_eq!(to_english_localized_string(&t, &cell_reference), "(5)^(4)");
}

#[test]
fn correct_parenthesis() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());

    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };

    let t = parser.parse("-(1 + 1)", &cell_reference);
    assert_eq!(to_english_localized_string(&t, &cell_reference), "-(1+1)");

    let t = parser.parse("1 - (3 + 4)", &cell_reference);
    assert_eq!(to_english_localized_string(&t, &cell_reference), "1-(3+4)");

    let t = parser.parse("-(1.05*(0.0284 + 0.0046) - 0.0284)", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "-(1.05*(0.0284+0.0046)-0.0284)"
    );

    let t = parser.parse("1 + (3+5)", &cell_reference);
    assert_eq!(to_english_localized_string(&t, &cell_reference), "1+(3+5)");

    let t = parser.parse("1 - (3+5)", &cell_reference);
    assert_eq!(to_english_localized_string(&t, &cell_reference), "1-(3+5)");

    let t = parser.parse("(1 - 3) - (3+5)", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "(1-3)-(3+5)"
    );

    let t = parser.parse("1 + (3<5)", &cell_reference);
    assert_eq!(to_english_localized_string(&t, &cell_reference), "1+(3<5)");
}

// Excel keeps every pair of parentheses a formula is written with, needed or not.
#[test]
fn typed_parentheses_are_kept_in_every_form() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for (formula, rc) in [
        ("(A1*2)+1", "(R[0]C[0]*2)+1"),
        ("((1+2))*3", "((1+2))*3"),
        ("-(1+2)", "-(1+2)"),
        ("(A1)", "(R[0]C[0])"),
        ("SUM((A1:A3))", "SUM((R[0]C[0]:R[2]C[0]))"),
        ("A1*2+1", "R[0]C[0]*2+1"),
    ] {
        let t = parser.parse(formula, &cell_reference);
        assert_eq!(to_english_localized_string(&t, &cell_reference), formula);
        assert_eq!(to_excel_string(&t, &cell_reference), formula);
        assert_eq!(to_rc_format(&t), rc);
    }
    let t = parser.parse("(A1)", &cell_reference);
    assert!(matches!(t, Node::ParenthesesKind { .. }));
    assert!(matches!(
        t.without_parentheses(),
        Node::ReferenceKind { .. }
    ));
}
