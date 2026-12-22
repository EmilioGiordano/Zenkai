#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::types::Cell;

// Computed by Excel 16.0, build 14334: the number in A1, the one searched, in A2, and whether
// the sorted searches take A1 as smaller. No search finds A2, though most pairs are equal for
// `=A1=A2`.
const EXCEL_PAIRS: [(&str, &str, bool); 8] = [
    ("=0.1+0.2", "0.3", false),
    ("=1234567890.12345+0.000001", "1234567890.12345", false),
    ("=2.1+0.2", "2.3", false),
    ("1E-20", "2E-20", true),
    ("1E-20", "0", false),
    ("=1/3", "0.333333333333333", false),
    ("=100+0.00000000000003", "100", false),
    ("=1.1*1.1", "1.21", false),
];

#[test]
fn lookups_give_the_answers_of_excel() {
    for (first, second, smaller) in EXCEL_PAIRS {
        let mut model = new_empty_model();
        model._set("A1", first);
        model._set("A2", second);
        model._set("B1", "7");
        let sorted = if smaller { "1" } else { "#N/A" };
        let formulas = [
            ("=MATCH(A2,A1:A1,0)", "#N/A"),
            ("=MATCH(A2,A1:A1,1)", sorted),
            ("=VLOOKUP(A2,A1:B1,2,FALSE)", "#N/A"),
            ("=XLOOKUP(A2,A1:A1,B1:B1)", "#N/A"),
            ("=XMATCH(A2,A1:A1,0)", "#N/A"),
            ("=XMATCH(A2,A1:A1,0,2)", "#N/A"),
            (
                "=ISNUMBER(LOOKUP(A2,A1:A1))",
                if smaller { "TRUE" } else { "FALSE" },
            ),
        ];
        for (row, (formula, _)) in (1..).zip(formulas) {
            model._set(&format!("Z{row}"), formula);
        }
        model.evaluate();
        for (row, (formula, expected)) in (1..).zip(formulas) {
            assert_eq!(
                model._get_text(&format!("Z{row}")),
                expected,
                "{formula} with {first} and {second}"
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

fn position(found: Option<usize>) -> String {
    found.map_or("#N/A".to_string(), |index| (index + 1).to_string())
}

// Sorted numbers a few binary steps apart, which 15 digits do not tell from each other, in
// column A ascending and in column B descending, against a search of the exact numbers.
#[test]
fn every_lookup_compares_the_exact_number() {
    const COUNT: usize = 12;
    let mut state = 0x2545_F491_4F6C_DD1D;
    for base in [1e-300, 1e-20, 0.3, 9.99999999999999, 1234567890.12345, 1e15] {
        for sign in [1.0, -1.0] {
            let mut bits = base.to_bits();
            let mut numbers: Vec<f64> = (0..2 * COUNT)
                .map(|_| {
                    bits += 1 + next(&mut state) % 3;
                    sign * f64::from_bits(bits)
                })
                .collect();
            numbers.sort_by(f64::total_cmp);
            // Every other number is searched without being in the lists.
            let listed: Vec<f64> = numbers.iter().copied().step_by(2).collect();
            let mut model = new_empty_model();
            let cells = &mut model.workbook.worksheets[0].sheet_data;
            let mut put = |row: usize, column: i32, value: f64| {
                cells.insert(row as i32, column, Cell::NumberCell { v: value, s: 0 });
            };
            for (index, &value) in listed.iter().enumerate() {
                put(index + 1, 1, value);
                put(COUNT - index, 2, value);
            }
            for (index, &value) in numbers.iter().enumerate() {
                put(index + 1, 4, value);
            }
            let mut expected = Vec::new();
            for (index, &value) in numbers.iter().enumerate() {
                let same = listed.iter().position(|&other| other == value);
                let smaller = listed.iter().rposition(|&other| other <= value);
                let larger = listed.iter().position(|&other| other >= value);
                let descending = larger.map(|at| COUNT - 1 - at);
                let row = index + 1;
                let formulas = [
                    (format!("=MATCH(D{row},A$1:A$12,0)"), same),
                    (format!("=XMATCH(D{row},A$1:A$12)"), same),
                    (format!("=XMATCH(D{row},A$1:A$12,0,2)"), same),
                    (
                        format!("=MATCH(XLOOKUP(D{row},A$1:A$12,A$1:A$12),A$1:A$12,0)"),
                        same,
                    ),
                    (
                        format!("=MATCH(VLOOKUP(D{row},A$1:B$12,1,FALSE),A$1:A$12,0)"),
                        same,
                    ),
                    (format!("=MATCH(D{row},A$1:A$12,1)"), smaller),
                    (
                        format!("=MATCH(LOOKUP(D{row},A$1:A$12),A$1:A$12,0)"),
                        smaller,
                    ),
                    (format!("=XMATCH(D{row},A$1:A$12,-1)"), smaller),
                    (format!("=XMATCH(D{row},A$1:A$12,-1,2)"), smaller),
                    (format!("=XMATCH(D{row},A$1:A$12,1)"), larger),
                    (format!("=XMATCH(D{row},A$1:A$12,1,2)"), larger),
                    (
                        format!("=MATCH(XLOOKUP(D{row},A$1:A$12,A$1:A$12,,1),A$1:A$12,0)"),
                        larger,
                    ),
                    (format!("=MATCH(D{row},B$1:B$12,-1)"), descending),
                ];
                for (column, (formula, found)) in (5..).zip(formulas) {
                    model
                        .set_user_input(0, row as i32, column, formula.clone())
                        .unwrap();
                    expected.push((row as i32, column, formula, position(found)));
                }
            }
            model.evaluate();
            for (row, column, formula, result) in expected {
                assert_eq!(
                    model.get_formatted_cell_value(0, row, column).unwrap(),
                    result,
                    "{formula} near {base:e}, sign {sign}"
                );
            }
        }
    }
}
