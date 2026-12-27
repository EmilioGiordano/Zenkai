#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

fn shown(formula: &str) -> String {
    let mut model = new_empty_model();
    model._set("C1", "word");
    model._set("C2", "'FALSE");
    model._set("C3", "'TRUE");
    model._set("C4", "TRUE");
    model._set("C6", "=1/0");
    model.new_defined_name("Word", None, "Sheet1!$C$1").unwrap();
    model.new_defined_name("No", None, "Sheet1!$C$2").unwrap();
    model._set("E1", formula);
    model.evaluate();
    model._get_text("E1")
}

#[test]
fn average_ignores_the_text_of_a_cell_another_function_gives() {
    for (formula, expected) in [
        ("=AVERAGE(IF(TRUE,C1),3)", "3"),
        ("=AVERAGE(CHOOSE(1,C1),3)", "3"),
        ("=AVERAGE(INDEX(C1:C2,1),3)", "3"),
        ("=AVERAGE(Word,3)", "3"),
        ("=AVERAGE((C1),3)", "3"),
        ("=AVERAGE(IF(TRUE,C4),3)", "3"),
        ("=AVERAGE(IF(TRUE,C5),3)", "3"),
        ("=AVERAGE(IF(TRUE,C6),3)", "#DIV/0!"),
        // IFERROR gives the value of the cell, and a text of its own is no cell.
        ("=AVERAGE(IFERROR(C1,0),3)", "#VALUE!"),
        ("=AVERAGE(IF(TRUE,\"word\"),3)", "#VALUE!"),
        ("=AVERAGE(IF(TRUE,\"5\"),3)", "4"),
    ] {
        assert_eq!(shown(formula), expected, "{formula}");
    }
}

#[test]
fn and_or_and_xor_ignore_the_text_of_a_cell_another_function_gives() {
    for (formula, expected) in [
        ("=AND(IF(TRUE,C1),TRUE)", "TRUE"),
        ("=AND(IF(TRUE,C2),TRUE)", "TRUE"),
        ("=AND(No,TRUE)", "TRUE"),
        ("=OR(IF(TRUE,C3),FALSE)", "FALSE"),
        ("=XOR(CHOOSE(1,C3),FALSE)", "FALSE"),
        ("=OR(IF(TRUE,C4),FALSE)", "TRUE"),
        ("=AND(IF(TRUE,C2))", "#VALUE!"),
        ("=OR(IF(TRUE,C6),FALSE)", "#DIV/0!"),
        ("=AND(IF(TRUE,\"FALSE\"),TRUE)", "FALSE"),
    ] {
        assert_eq!(shown(formula), expected, "{formula}");
    }
}
