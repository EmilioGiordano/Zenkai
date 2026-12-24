#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Zenkai's choice until typing it in Excel is measured: a formula over those rows may read itself.
#[test]
fn a_time_or_two_rows_after_a_sign_are_text() {
    for input in [
        "-10:30",
        "+10:30",
        "- 10:30",
        "-10:30:15",
        "-10:30 PM",
        "+10 PM",
        "-10:30:15.5",
        "-10:30:15,5",
        "-25:30",
        "-1:2",
        "-10:300",
        "-10:30 ",
        "+ 10:30:15 ",
        "-10:300 ",
    ] {
        let mut model = new_empty_model();
        model._set("A1", input);
        model._set("A2", "=ISTEXT(A1)");
        model.evaluate();
        assert!(!model._has_formula("A1"), "{input}");
        assert_eq!(model._get_text("A1"), input);
        assert_eq!(model._get_text("A2"), "TRUE", "{input}");
        assert_eq!(model.entered_number(input), None, "{input}");
    }
}

#[test]
fn anything_else_after_a_sign_reads_as_before() {
    for (input, formula) in [
        ("=-10:30", "=-10:30"),
        ("-SUM(10:30)", "=-SUM(10:30)"),
        ("-1/2", "=-1/2"),
        ("-4-2", "=-4-2"),
        ("-31/12/2026", "=-31/12/2026"),
        ("-31-12-2026", "=-31-12-2026"),
        ("+B1", "=+B1"),
    ] {
        let mut model = new_empty_model();
        model._set("A1", input);
        assert_eq!(model._get_formula("A1"), formula, "{input}");
    }
    let mut model = new_empty_model();
    for (cell, input) in [("A1", "-5.5"), ("A2", "+3"), ("A3", "-5%"), ("A4", "-$5")] {
        model._set(cell, input);
    }
    model._set("B1", "=COUNT(A1:A4)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "4");
}
