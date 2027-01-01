#![allow(clippy::unwrap_used)]

use std::{collections::HashMap, thread};

use crate::expressions::parser::stringify::{to_excel_string, to_rc_format};
use crate::expressions::parser::tests::utils::{new_parser, to_english_localized_string};
use crate::expressions::parser::Node;
use crate::expressions::types::CellReferenceRC;

const LONGEST: usize = 8_191;

fn on_a_stack_of<T: Send>(bytes: usize, job: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| {
        let thread = thread::Builder::new()
            .stack_size(bytes)
            .spawn_scoped(scope, job);
        thread.unwrap().join().unwrap()
    })
}

fn chains() -> Vec<String> {
    let mut chains: Vec<String> = ["+", "-", "*", "/", "&", "^", "=", "<>"]
        .iter()
        .map(|operator| {
            let link = format!("1{operator}");
            format!("{}1", link.repeat((LONGEST - 1) / link.len()))
        })
        .collect();
    chains.push(format!("1{}", "%".repeat(LONGEST - 1)));
    let nested = (0..256).fold("1".to_string(), |inner, _| format!("(1=1&1+1*1^{inner}%)"));
    chains.push(nested);
    chains
}

#[test]
fn a_formula_of_any_length_is_read_on_a_small_stack() {
    let cell = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for chain in chains() {
        let start = &chain[..12];
        let node: Node = on_a_stack_of(64 << 20, || {
            let mut parser = new_parser(vec!["Sheet1".to_string()], vec![], HashMap::new());
            parser.parse(&chain, &cell)
        });
        on_a_stack_of(1 << 20, || {
            assert!(!matches!(node, Node::ParseErrorKind { .. }), "{start}");
            assert!(
                to_english_localized_string(&node, &cell) == chain,
                "{start}"
            );
            assert!(to_rc_format(&node) == chain, "{start}");
            assert!(to_excel_string(&node, &cell) == chain, "{start}");
            let copy = node.clone();
            assert!(copy == node, "{start}");
            drop(copy);
            drop(node);
        });
    }
}

#[test]
fn a_plus_before_a_function_of_a_long_chain_is_parsed_on_a_small_stack() {
    let cell = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    for chain in chains().iter().filter(|chain| !chain.contains('(')) {
        let formula = format!("+ABS({chain})");
        on_a_stack_of(1 << 20, || {
            let mut parser = new_parser(vec!["Sheet1".to_string()], vec![], HashMap::new());
            let node = parser.parse(&formula, &cell);
            assert!(
                !matches!(node, Node::ParseErrorKind { .. }),
                "{}",
                &formula[..12]
            );
        });
    }
}

#[test]
fn a_power_of_a_power_reads_back_as_written() {
    let cell = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 1,
    };
    let mut parser = new_parser(vec!["Sheet1".to_string()], vec![], HashMap::new());
    for formula in [
        "2^3^2",
        "(2^3)^2",
        "2^(3^2)",
        "-2^3^2",
        "2^3^2%",
        "(1+2)^3^2",
    ] {
        let node = parser.parse(formula, &cell);
        let text = to_english_localized_string(&node, &cell);
        assert_eq!(text, formula);
        assert_eq!(parser.parse(&text, &cell), node);
    }
}
