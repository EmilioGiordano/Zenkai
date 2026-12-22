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

#[test]
fn vlookup_and_hlookup_look_for_every_element() {
    check(&[
        ("VLOOKUP({1,4,9},E1:F4,2,FALSE)", "{10,30,#N/A}"),
        ("VLOOKUP(E1:E4,E1:F4,2,FALSE)", "{10;20;30;40}"),
        ("VLOOKUP({3,0},E1:F4,2)", "{20,#N/A}"),
        ("VLOOKUP(2,E1:F4,{1,2,3},FALSE)", "{2,20,#REF!}"),
        ("VLOOKUP({2;4},E1:F4,{1,2},FALSE)", "{2;4}"),
        ("SUM(VLOOKUP(2,E1:F4,{1,2},FALSE))", "22"),
        ("VLOOKUP({1,#NUM!},E1:F4,2,FALSE)", "{10,#NUM!}"),
        ("VLOOKUP({1,3},{1,\"a\";3,\"b\"},2,FALSE)", "{\"a\",\"b\"}"),
        ("HLOOKUP({1,10},E1:F4,{1;2;3},FALSE)", "{1,10}"),
        ("HLOOKUP(10,E1:F4,{1;4;5},FALSE)", "{10;40;#REF!}"),
        ("VLOOKUP(4,E1:F4,2,FALSE)", "30"),
        ("HLOOKUP(10,E1:F4,3,FALSE)", "30"),
    ]);
}

#[test]
fn lookup_looks_for_every_element() {
    check(&[
        ("LOOKUP({1,3,0},E1:E4,F1:F4)", "{10,20,#N/A}"),
        ("LOOKUP({1;9},E1:F4)", "{10;40}"),
        ("LOOKUP(E1:E2,E1:E4,C1:C4)", "{\"box\";\"abc\"}"),
        ("LOOKUP({1,#REF!},E1:E4,F1:F4)", "{10,#REF!}"),
        ("LOOKUP({1,3},{1,3,5;\"a\",\"b\",\"c\"})", "{\"a\",\"b\"}"),
        ("LOOKUP(4,E1:E4,F1:F4)", "30"),
    ]);
}

#[test]
fn xmatch_looks_for_every_element() {
    check(&[
        ("XMATCH({2,1,9},E1:E4)", "{2,1,#N/A}"),
        ("XMATCH({3;0;9},E1:E4,1)", "{3;1;#N/A}"),
        ("XMATCH({3,0,9},E1:E4,-1)", "{2,#N/A,4}"),
        // One value with each way to search.
        ("XMATCH(2,{2,1,2},0,{1,-1})", "{1,3}"),
        ("XMATCH(3,E1:E4,{0,1,-1,9})", "{#N/A,3,2,#VALUE!}"),
        ("XMATCH(\"X*\",C1:C4,2)", "3"),
        ("XMATCH(4,E1:E4)", "3"),
    ]);
}

#[test]
fn xlookup_looks_for_every_element() {
    check(&[
        ("XLOOKUP({1,4,9},E1:E4,F1:F4)", "{10,30,#N/A}"),
        ("XLOOKUP({1,4,9},E1:E4,F1:F4,\"none\")", "{10,30,\"none\"}"),
        ("XLOOKUP({3,9},E1:E4,F1:F4,\"none\",1)", "{30,\"none\"}"),
        (
            "XLOOKUP(E1:E4,E1:E4,C1:C4)",
            "{\"box\";\"abc\";\"Xx\";\"1x\"}",
        ),
        ("XLOOKUP({1,#N/A},E1:E4,F1:F4,\"none\")", "{10,#N/A}"),
        ("SUM(XLOOKUP({1,2,9},E1:E4,F1:F4,0))", "30"),
        // Several lookups give one value each, even from a table two columns wide.
        ("XLOOKUP({1;4},E1:E4,E1:F4)", "{1;4}"),
        ("XLOOKUP({1,4},E1:E4,E1:F4)", "{1,4}"),
        ("XLOOKUP(4,E1:E4,E1:F4)", "{4,30}"),
        ("XLOOKUP(2,{1,2,2},{5,6,7},,0,{1,-1})", "{6,7}"),
        ("XLOOKUP(2,E1:E4*1,F1:F4*1)", "20"),
        ("XLOOKUP(2,E1:E4*1,E1:F4*1)", "{2,20}"),
        ("XLOOKUP(2,{1;2},{3,4;5,6})", "{5,6}"),
        ("XLOOKUP(4,E1:E4,F1:F4,,0,2)", "30"),
        ("XLOOKUP(5,E1:E4,F1:F4,\"none\",-1,2)", "30"),
    ]);
}

#[test]
fn a_typed_xlookup_spills_only_over_arrays() {
    let mut model = new_empty_model();
    for (row, value) in (1..).zip(["5", "7", "9"]) {
        model._set(&format!("A{row}"), value);
        model._set(&format!("B{row}"), &format!("=A{row}*10"));
    }
    model._set("D1", "=XLOOKUP(A2:A3,A1:A3,B1:B3)");
    model._set("E1", "=XLOOKUP(A3,A1:A3,B1:B3)");
    model.evaluate();
    assert_eq!(model._get_text("D1"), "70");
    assert_eq!(model._get_text("D2"), "90");
    assert_eq!(model._get_text("E1"), "90");
    assert!(model._get_cell("D1").dynamic_range().is_some());
    assert!(model._get_cell("E1").dynamic_range().is_none());
}

// INDEX gives a reference to its cell: it counts as one value, so the whole row comes back.
#[test]
fn a_mode_read_from_one_cell_is_one_lookup() {
    check(&[
        ("XLOOKUP(4,E1:E4,E1:F4,,INDEX(E1:F4,1,1))", "{4,30}"),
        ("VLOOKUP(4,E1:F4,INDEX(E1:F4,2,1),FALSE)", "30"),
        ("XMATCH(3,E1:E4,INDEX(E1:F4,1,1))", "3"),
    ]);
}
