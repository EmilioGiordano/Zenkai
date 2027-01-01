#![allow(clippy::unwrap_used)]

use crate::calc_result::CalcResult;
use crate::expressions::types::CellReferenceIndex;
use crate::incremental::Recalculation;
use crate::test::util::{edits_of, new_empty_model};

// Every function that needs only the numbers of a reference, written `[]` in each one.
const FUNCTIONS: &[&str] = &[
    "LARGE([],2)",
    "SMALL([],2)",
    "PERCENTILE.INC([],0.4)",
    "PERCENTILE.EXC([],0.4)",
    "PERCENTRANK.INC([],3)",
    "PERCENTRANK.EXC([],3)",
    "QUARTILE.INC([],1)",
    "QUARTILE.EXC([],2)",
    "TRIMMEAN([],0.5)",
    "MODE.SNGL([])",
    "SUM(MODE.MULT([]))",
    "RANK.EQ(3,[])",
    "RANK.AVG(3,[])",
    "SUM(FREQUENCY([],3)*{1;10})",
    "INDEX(FREQUENCY({1;3;5},[]),1)",
    "Z.TEST([],3)",
    "F.TEST([],{1,2,4})",
    "F.TEST({1,2,4},[])",
    "PROB([],[],0,9)",
];

fn over(function: &str, reference: &str) -> String {
    format!("={}", function.replace("[]", reference))
}

fn evaluated(cells: &[(String, String)], formula: &str) -> String {
    let mut model = new_empty_model();
    for (reference, value) in cells {
        model._set(reference, value);
    }
    model._set("DA1", formula);
    model.evaluate();
    model._get_text("DA1")
}

fn owned(cells: &[(&str, &str)]) -> Vec<(String, String)> {
    cells
        .iter()
        .map(|(cell, value)| (cell.to_string(), value.to_string()))
        .collect()
}

// Far more blanks than an array may hold, which are not kept.
#[test]
fn a_hundred_whole_columns_with_a_few_numbers_give_their_value() {
    let few = owned(&[
        ("B2", "3"),
        ("C2", "x"),
        ("D7", "1"),
        ("AA30", "3"),
        ("AB30", "TRUE"),
        ("CW9000", "7"),
    ]);
    let together: Vec<(String, String)> = (1..)
        .zip(["3", "1", "3", "7"])
        .map(|(row, value)| (format!("B{row}"), value.to_string()))
        .collect();
    let mut numbers = 0;
    for function in FUNCTIONS {
        let value = evaluated(&few, &over(function, "B:CW"));
        assert_eq!(
            value,
            evaluated(&together, &over(function, "B1:B4")),
            "{function}"
        );
        assert_ne!(value, "#VALUE!", "{function}");
        numbers += usize::from(!value.starts_with('#'));
    }
    // PROB alone gives an error, as these do not add up to 1.
    assert_eq!(numbers, FUNCTIONS.len() - 1);
    let probabilities = owned(&[("B2", "1"), ("B9", "2"), ("C2", "0.25"), ("C9", "0.75")]);
    let formula = "=PROB(B:B,C:C,2)";
    assert_eq!(evaluated(&probabilities, formula), "0.75");
}

fn two_columns(left: &[&str], right: &[&str]) -> Vec<(String, String)> {
    let column = |letter: &'static str, values: &[&str]| -> Vec<(String, String)> {
        (1..)
            .zip(values)
            .map(|(row, value)| (format!("{letter}{row}"), value.to_string()))
            .collect()
    };
    [column("A", left), column("B", right)].concat()
}

// The answers of Excel 16 to the cases of #1064. What is left of the first three adds up to 0.7.
#[test]
fn prob_leaves_out_the_pairs_without_two_numbers() {
    for (left, right, expected) in [
        (["1", "", "2", "3"], ["0.2", "0.3", "0.5", ""], ["#NUM!"; 4]),
        (
            ["1", "x", "2", "3"],
            ["0.2", "0.3", "0.5", "x"],
            ["#NUM!"; 4],
        ),
        (
            ["1", "x", "2", "3"],
            ["0.2", "0.3", "0.5", ""],
            ["#NUM!"; 4],
        ),
        (
            ["1", "", "2", "3"],
            ["0.2", "", "0.3", "0.5"],
            ["0", "0.2", "0.3", "0.5"],
        ),
        (
            ["1", "5", "2", "3"],
            ["0.2", "0.1", "0.2", "0.5"],
            ["0", "0.2", "0.2", "0.5"],
        ),
    ] {
        let cells = two_columns(&left, &right);
        for (value, expected) in (0..).zip(expected) {
            let formula = format!("=PROB(A1:A4,B1:B4,{value})");
            assert_eq!(evaluated(&cells, &formula), expected, "{formula} {cells:?}");
        }
    }
}

#[test]
fn prob_pairs_ranges_of_any_shape_and_arrays_by_position() {
    let cells = owned(&[
        ("A1", "1"),
        ("C1", "x"),
        ("B2", "2"),
        ("E1", "0.25"),
        ("F1", "9"),
        ("F2", "0.75"),
        ("G2", "7"),
    ]);
    for (formula, expected) in [
        ("=PROB(A1:C2,E1:G2,2)", "0.75"),
        ("=PROB(A:C,E:G,2)", "0.75"),
        ("=PROB({1,\"x\",2},{0.25,9,0.75},2)", "0.75"),
        ("=PROB(A1:C2,{0.25,9,\"\";\"\",0.75,7},2)", "0.75"),
        ("=PROB(A1:C2,E1:G1,2)", "#N/A"),
        ("=PROB(A5:C6,E5:G6,2)", "#DIV/0!"),
    ] {
        assert_eq!(evaluated(&cells, formula), expected, "{formula}");
    }
}

// On random sheets with texts, blanks, errors and spills, each function gives what it gives for
// the numbers that a reader of every cell finds, together in a column, or the error it meets.
#[test]
fn the_numbers_of_a_range_are_those_of_every_cell() {
    let values = [
        "1",
        "2",
        "3",
        "3",
        "7",
        "-2.5",
        "x",
        "'4",
        "TRUE",
        "=\"\"",
        "=1+1",
        "=SEQUENCE(2)",
        "=SEQUENCE(2,2)",
        "=1/0",
        "=NA()",
    ];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut random = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let corner = |row, column| CellReferenceIndex {
        sheet: 0,
        row,
        column,
    };
    let (mut with_numbers, mut with_errors) = (0, 0);
    for sheet in 0..60 {
        // Most sheets have no error, which would hide the rest.
        let kinds = if sheet % 3 == 0 {
            values.len()
        } else {
            values.len() - 2
        };
        let mut cells = Vec::new();
        for row in 1..=8 {
            for column in ["B", "C", "D", "E", "F"] {
                if random(10) < 3 {
                    cells.push((format!("{column}{row}"), values[random(kinds)].to_string()));
                }
            }
        }
        let mut model = new_empty_model();
        for (reference, value) in &cells {
            model._set(reference, value);
        }
        // Read from the same place, so that the spills are calculated in the same order.
        model._set("DA1", "=CONCAT(B1:F40)");
        model.evaluate();
        let read = model.values_from_range(corner(1, 2), corner(40, 6), corner(1, 105));
        let numbers: Vec<(String, String)> = match &read {
            Ok(read) => (1..)
                .zip(read.iter().flatten())
                .map(|(row, number)| (format!("B{row}"), number.to_string()))
                .collect(),
            Err(_) => Vec::new(),
        };
        for function in FUNCTIONS {
            let expected = match &read {
                Err(CalcResult::Error { error, .. }) => {
                    with_errors += 1;
                    error.to_string()
                }
                _ => {
                    with_numbers += 1;
                    evaluated(&numbers, &over(function, "B1:B60"))
                }
            };
            assert_eq!(
                evaluated(&cells, &over(function, "B1:F40")),
                expected,
                "sheet {sheet}: {function} over {cells:?}"
            );
        }
    }
    assert!(with_numbers > 0 && with_errors > 0);
}

// The formula is before the cells it reads, which are not calculated yet when it reads them.
#[test]
fn numbers_not_calculated_yet_or_written_by_a_spill_are_read() {
    let mut model = new_empty_model();
    model._set("A1", "=LARGE(B:CW,1)");
    model._set("A2", "=SMALL(B:CW,1)");
    model._set("B3", "=C9+1");
    model._set("C9", "=2*5");
    model._set("D20", "=SEQUENCE(4,1,-3,8)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "21");
    assert_eq!(model._get_text("A2"), "-3");
}

#[test]
fn an_edit_of_a_cell_of_the_range_calculates_the_formula() {
    // Without those that work on an array, which could spill and be evaluated with all the rest.
    let formulas: Vec<String> = FUNCTIONS
        .iter()
        .filter(|function| !function.contains('{') && !function.starts_with("SUM"))
        .map(|function| over(function, "B:CW"))
        .collect();
    let mut model = new_empty_model();
    for (cell, value) in [("B2", "3"), ("D7", "1"), ("AA30", "3"), ("CW90", "=B2+4")] {
        model._set(cell, value);
    }
    for (row, formula) in (1..).zip(&formulas) {
        model._set(&format!("DA{row}"), formula);
    }
    model.evaluate_indexed();
    // A number changed, a blank filled past the last row, a text, an error and a cell emptied.
    for (cell, value) in [
        ("B2", "5"),
        ("AZ5000", "9"),
        ("D7", "x"),
        ("E8", "=1/0"),
        ("E8", ""),
    ] {
        model._set(cell, value);
        let edited = model._parse_reference(cell);
        let key = (edited.sheet, edited.row, edited.column);
        model.evaluate_incremental(&edits_of(&[key]));
        assert_eq!(model.last_recalculation(), Recalculation::Incremental);
        let texts = |model: &crate::Model| -> Vec<String> {
            (1..=formulas.len())
                .map(|row| model._get_text(&format!("DA{row}")))
                .collect()
        };
        let incremental = texts(&model);
        model.evaluate_indexed();
        assert_eq!(incremental, texts(&model), "{cell} set to {value}");
        let is_error = value == "=1/0";
        assert_eq!(
            incremental[0] == "#DIV/0!",
            is_error,
            "{cell} set to {value}"
        );
    }
    assert_eq!(model._get_text("DA1"), "9");
}
