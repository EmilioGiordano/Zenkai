use crate::model::Model;
use crate::test::util::new_empty_model;

fn filled(cells: &[(&str, &str)]) -> Model<'static> {
    let mut model = new_empty_model();
    model.new_sheet();
    model.new_sheet();
    for (cell, value) in cells {
        model._set(cell, value);
    }
    model
}

// The value searched, the range, the match and search modes, and the position XMATCH gives in
// Excel 16, measured for #632, #1089 and #1093.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

// XLOOKUP must find the cell in the position of XMATCH.
fn check(model: &mut Model, cases: &[Case]) {
    for (value, range, mode, search, position) in cases {
        let xmatch = format!("=XMATCH({value},{range},{mode},{search})");
        let xlookup = format!("=ROW(XLOOKUP({value},{range},{range},,{mode},{search}))");
        model._set("Sheet3!A1", &xmatch);
        model._set("Sheet3!A2", &xlookup);
        model.evaluate();
        assert_eq!(model._get_text("Sheet3!A1"), *position, "{xmatch}");
        assert_eq!(model._get_text("Sheet3!A2"), *position, "{xlookup}");
    }
}

const WITH_BLANKS: [(&str, &str); 5] = [
    ("D1", "1"),
    ("D2", "2"),
    ("D5", "5"),
    ("D6", "6"),
    ("D9", "9"),
];

fn ten_numbers() -> Model<'static> {
    let mut model = filled(&[("K1", "1"), ("K2", "2"), ("K3", "3")]);
    for number in 1..=10 {
        model._set(&format!("A{number}"), &number.to_string());
        model._set(&format!("E{number}"), &(11 - number).to_string());
    }
    model
}

#[test]
fn a_binary_search_keeps_the_equal_value_it_finds_after_a_blank() {
    check(
        &mut filled(&WITH_BLANKS),
        &[("5", "Sheet1!D1:D9", "-1", "2", "5")],
    );
}

#[test]
fn a_binary_search_takes_a_blank_as_the_largest_item() {
    let mut model = filled(&WITH_BLANKS);
    for (cell, value) in [
        ("F1", "10"),
        ("F2", "9"),
        ("F5", "6"),
        ("F6", "5"),
        ("K1", "1"),
        ("K2", "2"),
        ("K3", "3"),
    ] {
        model._set(cell, value);
    }
    check(
        &mut model,
        &[
            ("1", "Sheet1!D1:D9", "-1", "2", "1"),
            ("2", "Sheet1!D1:D9", "-1", "2", "2"),
            ("3", "Sheet1!D1:D9", "-1", "2", "2"),
            ("5.5", "Sheet1!D1:D9", "-1", "2", "5"),
            ("6", "Sheet1!D1:D9", "-1", "2", "6"),
            ("8", "Sheet1!D1:D9", "-1", "2", "6"),
            ("9", "Sheet1!D1:D9", "-1", "2", "6"),
            ("10", "Sheet1!D1:D9", "-1", "2", "6"),
            ("1", "Sheet1!D1:D9", "1", "2", "1"),
            ("2", "Sheet1!D1:D9", "1", "2", "2"),
            ("3", "Sheet1!D1:D9", "1", "2", "3"),
            ("5", "Sheet1!D1:D9", "1", "2", "5"),
            ("5.5", "Sheet1!D1:D9", "1", "2", "6"),
            ("6", "Sheet1!D1:D9", "1", "2", "6"),
            ("8", "Sheet1!D1:D9", "1", "2", "7"),
            ("9", "Sheet1!D1:D9", "1", "2", "7"),
            ("10", "Sheet1!D1:D9", "1", "2", "7"),
            ("7", "Sheet1!F1:F9", "1", "-2", "4"),
            ("10", "Sheet1!K1:K10", "1", "2", "4"),
            ("10", "Sheet1!K1:K10", "1", "-2", "10"),
            ("10", "Sheet1!K1:K10", "-1", "2", "3"),
            ("10", "Sheet1!K1:K10", "0", "2", "#N/A"),
        ],
    );
}

#[test]
fn a_binary_search_among_other_types_and_repeats() {
    let mut model = filled(&[
        ("G1", "1"),
        ("G2", "2"),
        ("G3", "x"),
        ("G4", "TRUE"),
        ("G5", "=NA()"),
        ("G6", "6"),
        ("G7", "7"),
        ("H1", "1"),
        ("H2", "3"),
        ("H3", "3"),
        ("H4", "3"),
        ("H5", "5"),
    ]);
    check(
        &mut model,
        &[
            ("6", "Sheet1!G1:G7", "-1", "2", "2"),
            ("5", "Sheet1!G1:G7", "1", "2", "3"),
            ("3", "Sheet1!H1:H5", "1", "2", "2"),
            ("3", "Sheet1!H1:H5", "-1", "2", "2"),
        ],
    );
}

#[test]
fn a_binary_search_of_a_whole_column_that_ascends_finds_the_data() {
    let mut model = ten_numbers();
    model._set("C1", "Name");
    for number in 1..=10 {
        model._set(&format!("C{}", number + 1), &number.to_string());
    }
    check(
        &mut model,
        &[
            ("5", "Sheet1!A:A", "-1", "2", "5"),
            ("5.5", "Sheet1!A:A", "1", "2", "6"),
            ("5.5", "Sheet1!A:A", "-1", "2", "5"),
            ("5", "Sheet1!C:C", "-1", "2", "6"),
            ("10", "Sheet1!K:K", "-1", "2", "3"),
            ("10", "Sheet1!K:K", "0", "2", "#N/A"),
        ],
    );
}

#[test]
fn a_binary_search_of_a_whole_column_looks_at_the_blanks_after_its_data() {
    check(
        &mut ten_numbers(),
        &[
            ("5", "Sheet1!E:E", "1", "-2", "1048576"),
            ("5.5", "Sheet1!E:E", "-1", "-2", "#N/A"),
            ("10", "Sheet1!K:K", "1", "2", "4"),
            ("10", "Sheet1!K:K", "1", "-2", "1048576"),
        ],
    );
}

#[test]
fn a_binary_search_finds_the_same_equal_value_in_every_match_mode() {
    let mut model = filled(&[
        ("K1", "1"),
        ("K2", "2"),
        ("K3", "3"),
        ("M1", "3"),
        ("M2", "3"),
        ("M3", "5"),
        ("N1", "5"),
        ("N2", "3"),
        ("N3", "3"),
        ("P1", "1"),
        ("P2", "3"),
        ("P4", "3"),
        ("P5", "3"),
        ("P6", "5"),
        ("P7", "6"),
    ]);
    for mode in ["-1", "0", "1"] {
        check(
            &mut model,
            &[
                ("Sheet1!Z1", "Sheet1!K:K", mode, "2", "4"),
                ("Sheet1!Z1", "Sheet1!K:K", mode, "-2", "1048576"),
                ("Sheet1!Z1", "Sheet1!K1:K10", mode, "2", "4"),
                ("Sheet1!Z1", "Sheet1!K1:K10", mode, "-2", "10"),
                ("Sheet1!Z1", "Sheet1!W:W", mode, "2", "1"),
                ("Sheet1!Z1", "Sheet1!W:W", mode, "-2", "1048576"),
                ("3", "Sheet1!M1:M3", mode, "2", "1"),
                ("3", "Sheet1!N1:N3", mode, "-2", "3"),
                ("3", "Sheet1!P1:P7", mode, "2", "2"),
            ],
        );
    }
}

// The case and the answer of Excel are in XLOOKUP.xlsx, of the calc tests.
#[test]
fn a_binary_search_for_an_empty_argument_finds_the_first_blank_after_texts() {
    let mut model = filled(&[
        ("L1", "a"),
        ("L2", "b"),
        ("L3", "c"),
        ("L4", "d"),
        ("L5", "e"),
    ]);
    check(&mut model, &[("", "Sheet1!L:L", "1", "2", "6")]);
}

#[test]
fn an_empty_argument_is_looked_up_as_a_blank_cell() {
    let mut model = ten_numbers();
    for (cell, value) in [
        ("L1", "a"),
        ("L2", "b"),
        ("L3", "c"),
        ("J1", "FALSE"),
        ("J2", "TRUE"),
    ] {
        model._set(cell, value);
    }
    for value in ["", "Sheet1!Z1"] {
        for (mode, above, above_backwards) in [
            ("-1", "10", "1"),
            ("0", "#N/A", "#N/A"),
            ("1", "#N/A", "#N/A"),
        ] {
            check(
                &mut model,
                &[
                    (value, "Sheet1!A1:A10", mode, "1", above),
                    (value, "Sheet1!A1:A10", mode, "-1", above),
                    (value, "Sheet1!A1:A10", mode, "2", above),
                    (value, "Sheet1!A1:A10", mode, "-2", above_backwards),
                    (value, "Sheet1!A:A", mode, "1", "11"),
                    (value, "Sheet1!A:A", mode, "-1", "1048576"),
                    (value, "Sheet1!A:A", mode, "2", "11"),
                    (value, "Sheet1!A:A", mode, "-2", "1048576"),
                    (value, "Sheet1!L:L", mode, "1", "4"),
                    (value, "Sheet1!L:L", mode, "-1", "1048576"),
                    (value, "Sheet1!J:J", mode, "2", "3"),
                ],
            );
        }
    }
    for (mode, position) in [("-1", "2"), ("0", "#N/A"), ("1", "#N/A")] {
        check(
            &mut model,
            &[("Sheet1!Z1", "Sheet1!J1:J2", mode, "2", position)],
        );
    }
}

#[test]
fn an_exact_binary_search_misses_what_a_blank_hides() {
    let mut model = ten_numbers();
    for (cell, value) in WITH_BLANKS {
        model._set(cell, value);
    }
    check(
        &mut model,
        &[
            ("5", "Sheet1!D1:D9", "0", "2", "5"),
            ("9", "Sheet1!D1:D9", "0", "2", "#N/A"),
            ("5", "Sheet1!E:E", "0", "-2", "#N/A"),
            ("5", "Sheet1!E1:E10", "0", "-2", "6"),
        ],
    );
}

#[test]
fn a_binary_search_takes_no_wildcards() {
    let mut model = ten_numbers();
    for range in ["A1:A10", "E1:E10", "A:A", "E:E"] {
        for value in ["0", "5", "11"] {
            for search in ["2", "-2"] {
                let range = format!("Sheet1!{range}");
                let xmatch = format!("=XMATCH({value},{range},2,{search})");
                let xlookup = format!("=XLOOKUP({value},{range},{range},\"none\",2,{search})");
                model._set("Sheet3!A1", &xmatch);
                model._set("Sheet3!A2", &xlookup);
                model.evaluate();
                assert_eq!(model._get_text("Sheet3!A1"), "#VALUE!", "{xmatch}");
                assert_eq!(model._get_text("Sheet3!A2"), "#VALUE!", "{xlookup}");
            }
        }
    }
}

// A value in the last column makes the searches read all of the row.
#[test]
fn a_whole_row_cut_at_the_used_area_answers_as_when_all_of_it_is_read() {
    let mut model = filled(&[]);
    for (row, values) in [
        (1, ["1", "2", "", "5", "6", "", "9"]),
        (2, ["9", "6", "5", "", "2", "1", ""]),
        (3, ["4", "4", "4", "x", "TRUE", "", ""]),
    ] {
        for (column, value) in ('A'..='G').zip(values) {
            if !value.is_empty() {
                model._set(&format!("Sheet2!{column}{row}"), value);
            }
        }
    }
    let mut formulas = 0;
    for row in 1..=3 {
        for value in ["0", "4", "5", "10", "\"y\"", "Sheet1!Z99"] {
            for mode in ["-1", "0", "1"] {
                for search in ["2", "-2"] {
                    formulas += 1;
                    let range = format!("Sheet2!{row}:{row}");
                    let xmatch = format!("=XMATCH({value},{range},{mode},{search})");
                    let xlookup =
                        format!("=COLUMN(XLOOKUP({value},{range},{range},,{mode},{search}))");
                    model._set(&format!("Sheet3!A{formulas}"), &xmatch);
                    model._set(&format!("Sheet3!B{formulas}"), &xlookup);
                }
            }
        }
    }
    let answers = |model: &Model| -> Vec<(String, String)> {
        (1..=formulas)
            .map(|row| {
                let xmatch = model._get_text(&format!("Sheet3!A{row}"));
                let xlookup = model._get_text(&format!("Sheet3!B{row}"));
                (xmatch, xlookup)
            })
            .collect()
    };
    model.evaluate();
    let cut = answers(&model);
    model._set("Sheet2!XFD9", "1");
    model.evaluate();
    let read_whole = answers(&model);
    for (index, (cut, read_whole)) in cut.iter().zip(&read_whole).enumerate() {
        let formula = model._get_formula(&format!("Sheet3!A{}", index + 1));
        assert_eq!(cut, read_whole, "{formula}");
        assert_eq!(cut.0, cut.1, "{formula}");
    }
    assert!(cut.iter().any(|(xmatch, _)| xmatch == "16384"));
}
