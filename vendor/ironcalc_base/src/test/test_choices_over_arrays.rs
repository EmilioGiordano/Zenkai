#![allow(clippy::unwrap_used)]

use super::test_aggregates_over_arrays::check;
use crate::test::util::new_empty_model;

// E1:E4 holds 1, 2, 4 and 8, F1:F4 10, 20, 30 and 40, and C1:C4 box, abc, Xx and 1x.
#[test]
fn switch_chooses_for_every_element() {
    check(&[
        ("SWITCH({1,2,3},1,\"a\",2,\"b\")", "{\"a\",\"b\",#N/A}"),
        (
            "SWITCH({1;2;3},1,\"a\",2,\"b\",\"z\")",
            "{\"a\";\"b\";\"z\"}",
        ),
        ("SWITCH(E1:E4,2,C1:C4,8,F1:F4,0)", "{0;\"abc\";0;40}"),
        ("SWITCH(2,{1,2},\"y\",\"n\")", "{\"n\",\"y\"}"),
        ("SWITCH(2,1,\"x\",{1,2},\"y\",\"n\")", "{\"n\",\"y\"}"),
        ("SWITCH({1;2},1,{10,20},2,{30,40})", "{10,20;30,40}"),
        // The value missing for the third element is not the one chosen.
        (
            "SWITCH({1,2,3},1,{\"a\",\"b\"},\"z\")",
            "{\"a\",\"z\",\"z\"}",
        ),
        ("SWITCH({1,1,1},1,{\"a\",\"b\"})", "{\"a\",\"b\",#N/A}"),
        ("SWITCH({1,#DIV/0!},1,\"a\",\"z\")", "{\"a\",#DIV/0!}"),
        ("SUM(SWITCH(E1:E4,1,F1:F4,4,F1:F4,0))", "40"),
        ("SWITCH(2,1,\"a\",2,\"b\")", "\"b\""),
        ("SWITCH(E2:E2,2,\"b\")", "\"b\""),
        ("SWITCH(1,1,E1:E2)", "{1;2}"),
    ]);
}

#[test]
fn a_typed_switch_spills_only_over_arrays() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("C1", "=SWITCH(A1:A2,1,\"one\",\"other\")");
    model._set("D1", "=SWITCH(A2,1,\"one\",\"other\")");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "one");
    assert_eq!(model._get_text("C2"), "other");
    assert_eq!(model._get_text("D1"), "other");
    assert!(model._get_cell("C1").dynamic_range().is_some());
    assert!(model._get_cell("D1").dynamic_range().is_none());
}

// Each level reads the one inside it once: twice would take 2^30 evaluations.
#[test]
fn nested_switches_evaluate_each_argument_once() {
    let mut model = new_empty_model();
    let mut formula = "{1,2}".to_string();
    for _ in 0..30 {
        formula = format!("SWITCH({formula},1,2,2,1)");
    }
    model._set("A1", &format!("=SUM({formula}*{{1,10}})"));
    model.evaluate();
    assert_eq!(model._get_text("A1"), "21");
}
