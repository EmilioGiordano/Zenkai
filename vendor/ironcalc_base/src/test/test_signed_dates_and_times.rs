#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// Excel enters a date or a time after a sign as text; deliberate.
#[test]
fn a_date_or_a_time_after_a_sign_is_text() {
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
        "+5/3/2026",
        "-5/3/2026",
        "-31/12/2026",
        "-12/31/2026",
        "+2026-03-05",
        "-5/3/2026 10:30",
        "-31/12/2026 10:30",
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
