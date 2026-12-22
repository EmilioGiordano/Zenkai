#![allow(clippy::unwrap_used)]

use std::cmp::Ordering;

use crate::number_format::to_excel_precision;
use crate::test::util::new_empty_model;
use crate::types::Cell;

fn check(cells: &[(&str, &str)], expected: &[(&str, &str)]) {
    let mut model = new_empty_model();
    for (cell, value) in cells {
        model._set(cell, value);
    }
    for (row, (formula, _)) in (1..).zip(expected) {
        model._set(&format!("Z{row}"), formula);
    }
    model.evaluate();
    for (row, (formula, result)) in (1..).zip(expected) {
        assert_eq!(model._get_text(&format!("Z{row}")), *result, "{formula}");
    }
}

#[test]
fn numbers_near_zero_compare_as_excel_computes() {
    check(
        &[("A1", "1E-20")],
        &[
            ("=1E-20=0", "FALSE"),
            ("=1E-300=0", "FALSE"),
            ("=(0.1+0.2-0.3)=0", "FALSE"),
            ("=0.1+0.2=0.3", "TRUE"),
            ("=MATCH(0,A1:A1,0)", "#N/A"),
            ("=COUNTIF(A1:A1,0)", "0"),
        ],
    );
}

#[test]
fn numbers_near_zero_compare_by_their_value() {
    check(
        &[],
        &[
            ("=1E-20>0", "TRUE"),
            ("=1E-20<>0", "TRUE"),
            ("=1E-20<=0", "FALSE"),
            ("=1E-20<2E-20", "TRUE"),
            ("=-1E-20<0", "TRUE"),
            ("=0.1+0.2>0.3", "FALSE"),
            ("=0.1+0.2<=0.3", "TRUE"),
            ("=SWITCH(1E-20,0,\"zero\",\"other\")", "other"),
        ],
    );
}

#[test]
fn criteria_tell_small_numbers_apart() {
    check(
        &[
            ("A1", "1E-20"),
            ("A2", "0"),
            ("A3", "2E-20"),
            ("A4", "=0.1+0.2"),
            ("A5", "0.3"),
            ("B1", "1"),
            ("B2", "10"),
            ("B3", "100"),
            ("B4", "1000"),
            ("B5", "10000"),
        ],
        &[
            ("=SUMIF(A1:A5,0,B1:B5)", "10"),
            ("=SUMIF(A1:A5,\"=0\",B1:B5)", "10"),
            ("=SUMIF(A1:A5,1E-20,B1:B5)", "1"),
            ("=SUMIF(A1:A5,\"1E-20\",B1:B5)", "1"),
            ("=SUMIF(A1:A5,\"<>0\",B1:B5)", "11101"),
            ("=SUMIF(A1:A5,0.3,B1:B5)", "11000"),
            ("=SUMIF(A1:A5,\"<>0.3\",B1:B5)", "111"),
            ("=SUMIF(A1:A5,C1,B1:B5)", "10"),
        ],
    );
}

#[test]
fn database_criteria_tell_small_numbers_apart() {
    check(
        &[
            ("A1", "n"),
            ("A2", "1E-20"),
            ("A3", "0"),
            ("A4", "=0.1+0.2"),
            ("C1", "n"),
            ("C2", "0"),
            ("D1", "n"),
            ("D2", "'=0"),
            ("E1", "n"),
            ("E2", "0.3"),
        ],
        &[
            ("=DCOUNT(A1:A4,\"n\",C1:C2)", "1"),
            ("=DCOUNT(A1:A4,\"n\",D1:D2)", "1"),
            ("=DCOUNT(A1:A4,\"n\",E1:E2)", "1"),
        ],
    );
}

#[test]
fn sorted_searches_tell_small_numbers_apart() {
    check(
        &[("A1", "0"), ("A2", "1E-20"), ("A3", "2E-20"), ("A4", "1")],
        &[
            ("=MATCH(0,A1:A4,1)", "1"),
            ("=MATCH(1E-20,A1:A4,1)", "2"),
            ("=MATCH(2E-20,A1:A4,1)", "3"),
        ],
    );
}

#[test]
fn sort_orders_small_numbers() {
    let mut model = new_empty_model();
    model._set("A1", "2E-20");
    model._set("A2", "1E-20");
    model._set("A3", "0");
    model._set("B1", "=SORT(A1:A3)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "0");
    assert_eq!(model._get_text("B2"), "1E-20");
    assert_eq!(model._get_text("B3"), "2E-20");
}

// Computed by Excel 16.0, build 14334: the number in A1, the one in A2 and how A1 compares.
const EXCEL_PAIRS: [(&str, &str, Ordering); 8] = [
    ("=0.1+0.2", "0.3", Ordering::Equal),
    (
        "=1234567890.12345+0.000001",
        "1234567890.12345",
        Ordering::Equal,
    ),
    ("=2.1+0.2", "2.3", Ordering::Equal),
    ("1E-20", "2E-20", Ordering::Less),
    ("1E-20", "0", Ordering::Greater),
    ("=1/3", "0.333333333333333", Ordering::Equal),
    ("=100+0.00000000000003", "100", Ordering::Equal),
    ("=1.1*1.1", "1.21", Ordering::Equal),
];

#[test]
fn comparisons_and_criteria_give_the_answers_of_excel() {
    for (first, second, order) in EXCEL_PAIRS {
        let count = |holds: bool| if holds { "1" } else { "0" };
        let truth = |holds: bool| if holds { "TRUE" } else { "FALSE" };
        check(
            &[("A1", first), ("A2", second)],
            &[
                ("=A1=A2", truth(order.is_eq())),
                ("=A1>A2", truth(order.is_gt())),
                ("=COUNTIF(A1:A1,A2)", count(order.is_eq())),
                ("=COUNTIF(A1:A1,\"=\"&A2)", count(order.is_eq())),
                ("=COUNTIF(A1:A1,\"<>\"&A2)", count(order.is_ne())),
                ("=COUNTIF(A1:A1,\">\"&A2)", count(order.is_gt())),
                ("=COUNTIF(A1:A1,\"<=\"&A2)", count(order.is_le())),
                ("=COUNTIF(A1:A1,\">=\"&A2)", count(order.is_ge())),
                ("=COUNTIF(A1:A1,\"<\"&A2)", count(order.is_lt())),
                ("=SWITCH(A1,A2,1,0)", count(order.is_eq())),
                ("=ROWS(UNIQUE(A1:A2))", "2"),
            ],
        );
    }
}

#[test]
fn database_criteria_compare_fifteen_digits() {
    for (first, second, order) in EXCEL_PAIRS {
        for (operator, holds) in [
            ("=", order.is_eq()),
            ("<>", order.is_ne()),
            (">", order.is_gt()),
            ("<=", order.is_le()),
            (">=", order.is_ge()),
            ("<", order.is_lt()),
        ] {
            let criterion = format!("=\"{operator}\"&A2");
            check(
                &[
                    ("A1", first),
                    ("A2", second),
                    ("E1", "n"),
                    ("E2", "=A1"),
                    ("F1", "n"),
                    ("F2", criterion.as_str()),
                ],
                &[("=DCOUNT(E1:E2,1,F1:F2)", if holds { "1" } else { "0" })],
            );
        }
    }
}

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state >> 16
}

// Every function that asks whether two numbers are equal gives the answer of the 15 digits
// Excel compares, for numbers a few binary steps apart at any size.
#[test]
fn every_equality_compares_fifteen_digits() {
    const PAIRS: i32 = 600;
    const BASES: [f64; 10] = [
        0.0,
        1e-300,
        1e-20,
        2.2e-16,
        0.3,
        0.0999999999999999,
        1.0,
        9.99999999999999,
        1234567890.12345,
        1e15,
    ];
    let mut state = 0x2545_F491_4F6C_DD1D;
    let mut model = new_empty_model();
    let mut pairs = Vec::new();
    for row in 1..=PAIRS {
        let base = BASES[next(&mut state) as usize % BASES.len()];
        let first = f64::from_bits(base.to_bits() + next(&mut state) % 100);
        let second = match next(&mut state) % 8 {
            0 => 0.0,
            1 => -first,
            _ => f64::from_bits(base.to_bits() + next(&mut state) % 100),
        };
        for (column, value) in [(1, first), (2, second)] {
            model.workbook.worksheets[0].sheet_data.insert(
                row,
                column,
                Cell::NumberCell { v: value, s: 0 },
            );
        }
        for (column, formula) in [
            ("C", format!("=IF(A{row}=B{row},1,0)")),
            ("D", format!("=IF(A{row}<>B{row},0,1)")),
            ("E", format!("=COUNTIF(A{row}:A{row},B{row})")),
            ("F", format!("=SWITCH(A{row},B{row},1,0)")),
        ] {
            model._set(&format!("{column}{row}"), &formula);
        }
        pairs.push((first, second));
    }
    model.evaluate();
    let mut equal_pairs = 0;
    for (row, (first, second)) in (1..).zip(pairs) {
        let equal = to_excel_precision(first, 15) == to_excel_precision(second, 15);
        equal_pairs += i32::from(equal);
        for column in ["C", "D", "E", "F"] {
            assert_eq!(
                model._get_text(&format!("{column}{row}")),
                i32::from(equal).to_string(),
                "{column}: {first:e} against {second:e}"
            );
        }
    }
    assert!((PAIRS / 20..PAIRS - PAIRS / 20).contains(&equal_pairs));
}
