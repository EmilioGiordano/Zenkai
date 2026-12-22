#![allow(clippy::unwrap_used)]

use super::test_aggregates_over_arrays::check;
use crate::test::util::new_empty_model;

// E1:E4 holds 1, 2, 4 and 8, F1:F4 10, 20, 30 and 40, and C1:C4 box, abc, Xx and 1x.
#[test]
fn match_looks_for_every_element() {
    check(&[
        ("MATCH({2,1,9},E1:E4,0)", "{2,1,#N/A}"),
        ("MATCH({1,3,9,0},E1:E4)", "{1,2,4,#N/A}"),
        ("MATCH({30;5;50},{40;30;20;10},-1)", "{2;4;#N/A}"),
        ("MATCH(E1:E3,E1:E4,0)", "{1;2;3}"),
        ("MATCH(G1:G2,E1:E4,0)", "{#N/A;#N/A}"),
        ("MATCH({#DIV/0!,1},E1:E4,0)", "{#DIV/0!,1}"),
        ("MATCH({\"*x\",\"abc\"},C1:C4,0)", "{1,2}"),
        // One value with each way to match.
        ("MATCH(3,E1:E4,{0,1})", "{#N/A,2}"),
        ("SUMPRODUCT(--ISNUMBER(MATCH(E1:E4,{2,8},0)))", "2"),
        ("MATCH(E2:E2,E1:E4,0)", "2"),
        ("MATCH(4,E1:E4,0)", "3"),
    ]);
}

#[test]
fn a_typed_match_spills_only_over_arrays() {
    let mut model = new_empty_model();
    for (row, value) in (1..).zip(["5", "7", "9"]) {
        model._set(&format!("A{row}"), value);
    }
    model._set("C1", "=MATCH(A2:A3,A1:A3,0)");
    model._set("D1", "=MATCH(A3,A1:A3,0)");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "2");
    assert_eq!(model._get_text("C2"), "3");
    assert_eq!(model._get_text("D1"), "3");
    assert!(model._get_cell("C1").dynamic_range().is_some());
    assert!(model._get_cell("D1").dynamic_range().is_none());
}
