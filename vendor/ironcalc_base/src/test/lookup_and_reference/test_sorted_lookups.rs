#![allow(clippy::unwrap_used)]

use crate::model::Model;
use crate::test::util::new_empty_model;

fn filled(cells: &[(&str, &str)]) -> Model<'static> {
    let mut model = new_empty_model();
    for (cell, value) in cells {
        model._set(cell, value);
    }
    model
}

fn check(model: &mut Model, cases: &[(&str, &str)]) {
    for (formula, expected) in cases {
        model._set("Z1", &format!("={formula}"));
        model.evaluate();
        assert_eq!(model._get_text("Z1"), *expected, "{formula}");
    }
}

// 1 to 10 in A with 100 to 1000 in B, and the same in rows 20 and 21.
fn numbers_from_one_to_ten() -> Model<'static> {
    let mut model = new_empty_model();
    for number in 1..=10 {
        model._set(&format!("A{number}"), &number.to_string());
        model._set(&format!("B{number}"), &(number * 100).to_string());
        let column = char::from(b'A' + number as u8 - 1);
        model._set(&format!("{column}20"), &number.to_string());
        model._set(&format!("{column}21"), &(number * 100).to_string());
    }
    model
}

#[test]
fn a_range_longer_than_its_data_gives_the_last_match() {
    check(
        &mut numbers_from_one_to_ten(),
        &[
            ("VLOOKUP(5,A1:B10,2)", "500"),
            ("VLOOKUP(5,A1:B19,2)", "500"),
            ("VLOOKUP(5,A1:B19,2,TRUE)", "500"),
            ("VLOOKUP(5.5,A1:B19,2)", "500"),
            ("VLOOKUP(50,A1:B19,2)", "1000"),
            ("VLOOKUP(0,A1:B19,2)", "#N/A"),
            ("HLOOKUP(5,A20:Y21,2)", "500"),
            ("HLOOKUP(50,A20:Y21,2)", "1000"),
            ("LOOKUP(5,A1:A19,B1:B19)", "500"),
            ("LOOKUP(50,A1:A19,B1:B19)", "1000"),
            ("LOOKUP(5,A1:B19)", "500"),
            ("MATCH(5,A1:A19)", "5"),
            ("MATCH(9,A1:A19,1)", "9"),
            ("MATCH(1E+300,A1:A19)", "10"),
            ("MATCH(5,A20:Y20)", "5"),
            ("MATCH(5,A2:A19)", "4"),
            ("MATCH(5,C1:C19)", "#N/A"),
            ("SUM(VLOOKUP({2,5,50},A1:B19,2))", "1700"),
        ],
    );
}

#[test]
fn a_whole_column_gives_the_last_match() {
    let mut model = filled(&[("A1", "1"), ("A2", "5"), ("A3", "9")]);
    model._set("B1", "one");
    model._set("B2", "five");
    model._set("B3", "nine");
    model._set("D1", "=VLOOKUP(6,A:B,2)");
    model._set("D2", "=LOOKUP(6,A:A,B:B)");
    model._set("D3", "=MATCH(1E+300,A:A)");
    model.evaluate();
    let values = ["D1", "D2", "D3"].map(|cell| model._get_text(cell));
    assert_eq!(values, ["five", "five", "3"]);
}

#[test]
fn a_header_is_no_match_for_a_number() {
    let mut model = filled(&[("A1", "Name"), ("A2", "1"), ("A3", "5"), ("A4", "9")]);
    check(
        &mut model,
        &[
            ("MATCH(1,A1:A4)", "2"),
            ("MATCH(5,A1:A4)", "3"),
            ("MATCH(6,A1:A40)", "3"),
            ("MATCH(0,A1:A40)", "#N/A"),
            ("MATCH(\"Name\",A1:A40)", "1"),
            ("MATCH(\"zz\",A1:A40)", "1"),
            ("MATCH(\"a\",A1:A40)", "#N/A"),
        ],
    );
}

#[test]
fn blanks_between_the_data_are_passed_over() {
    let values = [(1, 1), (2, 2), (5, 5), (6, 6), (9, 9)];
    let mut model = new_empty_model();
    for (row, value) in values {
        model._set(&format!("A{row}"), &value.to_string());
        model._set(&format!("B{row}"), &(-value).to_string());
    }
    for last in [9, 12, 40] {
        for target in 0..12 {
            let last_match = values.iter().rev().find(|(_, value)| *value <= target);
            let expected = last_match.map_or("#N/A".to_string(), |(row, _)| row.to_string());
            let up = format!("MATCH({target},A1:A{last})");
            let down = format!("MATCH({},B1:B{last},-1)", -target);
            check(
                &mut model,
                &[
                    (up.as_str(), expected.as_str()),
                    (down.as_str(), expected.as_str()),
                ],
            );
        }
    }
}

#[test]
fn a_descending_search_passes_over_blanks_and_other_types() {
    let mut model = filled(&[("A1", "Name"), ("A2", "9"), ("A3", "5"), ("A5", "1")]);
    check(
        &mut model,
        &[
            ("MATCH(9,A1:A40,-1)", "2"),
            ("MATCH(6,A1:A40,-1)", "2"),
            ("MATCH(5,A1:A40,-1)", "3"),
            ("MATCH(1,A1:A40,-1)", "5"),
            ("MATCH(-3,A1:A40,-1)", "5"),
            ("MATCH(10,A1:A40,-1)", "#N/A"),
            ("MATCH(\"M\",A1:A40,-1)", "1"),
        ],
    );
}

#[test]
fn a_value_matches_only_its_own_type() {
    check(
        &mut new_empty_model(),
        &[
            ("MATCH(5,{1,2,\"x\",5,6})", "4"),
            ("MATCH(5,{1,2,TRUE,5,6})", "4"),
            ("MATCH(5,{1,2,#N/A,5,6})", "4"),
            ("MATCH(5,{\"a\",\"b\"})", "#N/A"),
            ("MATCH(\"c\",{\"a\",\"b\",5,\"d\"})", "2"),
            ("MATCH(TRUE,{1,\"a\",FALSE,TRUE})", "4"),
            ("MATCH(FALSE,{1,\"a\",TRUE})", "#N/A"),
        ],
    );
}

#[test]
fn a_blank_searched_counts_as_zero() {
    let mut model = filled(&[("A1", "-1"), ("A2", "0"), ("A3", "1")]);
    check(
        &mut model,
        &[
            ("VLOOKUP(Y1,A1:A3,1)", "0"),
            ("VLOOKUP(Y1,A1:A40,1)", "0"),
            ("LOOKUP(Y1,A1:A40)", "0"),
        ],
    );
}
