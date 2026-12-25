use std::collections::HashMap;

use crate::expressions::lexer::LexerMode;

use crate::expressions::parser::stringify::{to_excel_string, to_rc_format};
use crate::expressions::parser::tests::utils::{new_parser, to_english_localized_string};
use crate::expressions::parser::Node;
use crate::expressions::types::CellReferenceRC;

struct Formula<'a> {
    formula_a1: &'a str,
    formula_r1c1: &'a str,
}

#[test]
fn test_parser_formulas_with_full_ranges() {
    let worksheets = vec!["Sheet1".to_string(), "Second Sheet".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());

    let formulas = vec![
        Formula {
            formula_a1: "IF(C:D>2,B5,SUM(D:D))",
            formula_r1c1: "IF(R1C[2]:R1048576C[3]>2,R[4]C[1],SUM(R1C[3]:R1048576C[3]))",
        },
        Formula {
            formula_a1: "A:A",
            formula_r1c1: "R1C[0]:R1048576C[0]",
        },
        Formula {
            formula_a1: "SUM(3:3)",
            formula_r1c1: "SUM(R[2]C1:R[2]C16384)",
        },
        Formula {
            formula_a1: "SUM($3:$3)",
            formula_r1c1: "SUM(R3C1:R3C16384)",
        },
        Formula {
            formula_a1: "SUM(Sheet1!3:$3)",
            formula_r1c1: "SUM(Sheet1!R[2]C1:R3C16384)",
        },
        Formula {
            formula_a1: "SUM('Second Sheet'!C:D)",
            formula_r1c1: "SUM('Second Sheet'!R1C[2]:R1048576C[3])",
        },
    ];

    // Reference cell is Sheet1!A1
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for formula in &formulas {
        let t = parser.parse(
            formula.formula_a1,
            &CellReferenceRC {
                sheet: "Sheet1".to_string(),
                row: 1,
                column: 1,
            },
        );
        assert_eq!(to_rc_format(&t), formula.formula_r1c1);
        assert_eq!(
            to_english_localized_string(&t, &cell_reference),
            formula.formula_a1
        );
    }

    // Now the inverse
    parser.set_lexer_mode(LexerMode::R1C1);
    for formula in &formulas {
        let t = parser.parse(
            formula.formula_r1c1,
            &CellReferenceRC {
                sheet: "Sheet1".to_string(),
                row: 1,
                column: 1,
            },
        );
        assert_eq!(to_rc_format(&t), formula.formula_r1c1);
        assert_eq!(
            to_english_localized_string(&t, &cell_reference),
            formula.formula_a1
        );
    }
}

#[test]
fn test_range_inverse_order() {
    let worksheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());

    // Reference cell is Sheet1!A1
    let cell_reference = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };

    // D4:C2 => C2:D4
    let t = parser.parse(
        "SUM(D4:C2)*SUM(Sheet2!D4:C20)*SUM($C$20:D4)",
        &cell_reference,
    );
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "SUM(C2:D4)*SUM(Sheet2!C4:D20)*SUM($C4:D$20)".to_string()
    );
}

#[test]
fn ranges_that_end_in_a_function_or_a_name_are_written_as_they_are_read() {
    let worksheets = vec!["Sheet1".to_string(), "Second Sheet".to_string()];
    let names = vec![("Total".to_string(), None, "Sheet1!$B$3".to_string())];
    let mut parser = new_parser(worksheets, names, HashMap::new());
    let cell = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 4,
        column: 4,
    };
    for (a1, r1c1) in [
        (
            "SUM('Second Sheet'!B1:INDEX('Second Sheet'!B:B,3))",
            "SUM('Second Sheet'!R[-3]C[-2]:INDEX('Second Sheet'!R1C[-2]:R1048576C[-2],3))",
        ),
        (
            "SUM(Sheet1!$B$1:OFFSET(Sheet1!$B$1,2,0))",
            "SUM(Sheet1!R1C2:OFFSET(Sheet1!R1C2,2,0))",
        ),
        (
            "SUM($A$1:INDEX($A:$A,5))",
            "SUM(R1C1:INDEX(R1C1:R1048576C1,5))",
        ),
        (
            "SUM(A$1:INDEX(A:A,ROW()))",
            "SUM(R1C[-3]:INDEX(R1C[-3]:R1048576C[-3],ROW()))",
        ),
        (
            "SUM('Second Sheet'!$B1:Total)",
            "SUM('Second Sheet'!R[-3]C2:Total)",
        ),
        (
            "SUM(Sheet1!B1:'Second Sheet'!B2)",
            "SUM(Sheet1!R[-3]C[-2]:'Second Sheet'!R[-2]C[-2])",
        ),
    ] {
        parser.set_lexer_mode(LexerMode::A1);
        let typed = parser.parse(a1, &cell);
        assert_eq!(to_rc_format(&typed), r1c1);
        parser.set_lexer_mode(LexerMode::R1C1);
        let stored = parser.parse(r1c1, &cell);
        assert_eq!(stored, typed, "{a1}");
        assert_eq!(to_english_localized_string(&stored, &cell), a1);
        assert_eq!(to_excel_string(&stored, &cell), a1);
    }
}

#[test]
fn a_cell_of_the_own_sheet_after_one_of_another_stays_on_its_sheet() {
    let worksheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());
    let cell = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for (typed, written) in [
        ("SUM(Sheet2!A1: B2)", "SUM(Sheet2!A1:(B2))"),
        ("SUM(Sheet2!A1 :B2:C3)", "SUM(Sheet2!A1:(B2:C3))"),
        ("SUM(Sheet2!A1:(B2))", "SUM(Sheet2!A1:(B2))"),
        ("SUM(A1: B2)", "SUM(A1:B2)"),
    ] {
        let node = parser.parse(typed, &cell);
        assert_eq!(to_english_localized_string(&node, &cell), written);
        let again = parser.parse(written, &cell);
        assert_eq!(to_english_localized_string(&again, &cell), written);
    }
}

#[test]
fn a_range_without_an_end_and_one_over_several_sheets_are_not_read() {
    let worksheets = vec!["Sheet1".to_string()];
    let mut parser = new_parser(worksheets, vec![], HashMap::new());
    let cell = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let long = "Sheet1!A1:".repeat(5_000);
    for formula in [
        "A1:",
        "Sheet1!A1:",
        "SUM(Sheet1!$A$1:)",
        "Q1:Q4!$A$1",
        long.as_str(),
    ] {
        let node = parser.parse(formula, &cell);
        assert!(matches!(node, Node::ParseErrorKind { .. }), "{formula}");
        assert_eq!(to_english_localized_string(&node, &cell), formula);
    }
}
