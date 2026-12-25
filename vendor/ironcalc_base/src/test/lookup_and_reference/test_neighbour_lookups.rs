#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Column, lookup value, and the position Excel 2021 finds for the next smaller item from the
// first and from the last, and for the next larger one from the first and from the last.
const MEASURED: [(&str, &str, [&str; 4]); 17] = [
    ("A", "0", ["3", "3", "1", "1"]),
    ("A", "-1", ["3", "3", "1", "1"]),
    ("A", "8", ["1", "1", "2", "2"]),
    ("A", "\"\"", ["1", "1", "2", "2"]),
    ("A", "FALSE", ["1", "1", "2", "2"]),
    ("A", "Z99", ["2", "2", "2", "2"]),
    ("B", "\"\"", ["#N/A", "#N/A", "1", "1"]),
    ("B", "\"a\"", ["#N/A", "#N/A", "1", "1"]),
    ("B", "\"z\"", ["1", "1", "2", "3"]),
    ("B", "Z99", ["2", "3", "2", "3"]),
    ("C", "0", ["#N/A", "#N/A", "1", "3"]),
    ("C", "FALSE", ["#N/A", "#N/A", "1", "3"]),
    ("D", "FALSE", ["#N/A", "#N/A", "1", "1"]),
    ("D", "TRUE", ["1", "1", "1", "1"]),
    ("E", "8", ["1", "1", "2", "2"]),
    ("E", "Z99", ["3", "3", "3", "3"]),
    ("A", "NA()", ["#N/A", "#N/A", "#N/A", "#N/A"]),
];

#[test]
fn a_blank_is_the_largest_item_of_a_search_for_a_neighbour() {
    let mut model = new_empty_model();
    // C1:C3 is blank, and so is the end of the others.
    for (cell, input) in [
        ("A1", "5"),
        ("A3", "-3"),
        ("B1", "b"),
        ("D1", "TRUE"),
        ("E1", "5"),
        ("E2", "=NA()"),
        ("K1", "1"),
        ("K2", "2"),
        ("K3", "3"),
    ] {
        model._set(cell, input);
    }
    let searches = [("-1", "1"), ("-1", "-1"), ("1", "1"), ("1", "-1")];
    for (column, value, expected) in MEASURED {
        for ((mode, search), position) in searches.into_iter().zip(expected) {
            let range = format!("{column}1:{column}3");
            let xmatch = format!("=XMATCH({value},{range},{mode},{search})");
            let xlookup = format!("=XLOOKUP({value},{range},K1:K3,,{mode},{search})");
            model._set("M1", &xmatch);
            model._set("M2", &xlookup);
            model.evaluate();
            assert_eq!(model._get_text("M1"), position, "{xmatch}");
            assert_eq!(model._get_text("M2"), position, "{xlookup}");
        }
    }
}

#[test]
fn an_error_looked_up_is_the_result() {
    let mut model = new_empty_model();
    model._set("A1", "=1/0");
    model._set("A2", "5");
    for mode in ["0", "-1", "1"] {
        model._set("M1", &format!("=XMATCH(A1,A1:A2,{mode})"));
        model._set("M2", &format!("=XLOOKUP(A1,A1:A2,A1:A2,\"no\",{mode})"));
        model.evaluate();
        assert_eq!(model._get_text("M1"), "#DIV/0!", "{mode}");
        assert_eq!(model._get_text("M2"), "#DIV/0!", "{mode}");
    }
}
