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
    model.new_defined_name("Several", None, "{1,2,3}").unwrap();
    model
        .new_defined_name("Flags", None, "{TRUE,FALSE}")
        .unwrap();
    for (cell, value) in [("B1", "10"), ("B2", "20"), ("B3", "30")] {
        model._set(cell, value);
    }
    model._set("E1", formula);
    model.evaluate();
    model._get_text("E1")
}

#[test]
fn average_ignores_the_text_of_a_cell_another_function_gives() {
    for (formula, expected) in [
        ("=AVERAGE(IF(TRUE,C1),3)", "3"),
        ("=AVERAGE(CHOOSE(1,C1),3)", "3"),
        ("=AVERAGE(CHOOSE(1,Word),3)", "3"),
        ("=AVERAGE(CHOOSE(1,IF(TRUE,C1)),3)", "3"),
        ("=AVERAGE(CHOOSE(1,INDEX(C1:C2,1)),3)", "3"),
        ("=LET(x,C1,AVERAGE(CHOOSE(1,x),3))", "3"),
        ("=AVERAGE(CHOOSE(1,B1:B3))", "20"),
        ("=AVERAGE(CHOOSE(1,\"5\"),3)", "4"),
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
        ("=AND(CHOOSE(1,No),TRUE)", "TRUE"),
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

#[test]
fn several_positions_of_index_still_give_several_values() {
    for (formula, expected) in [
        ("=AVERAGE(INDEX(B1:B3,ROW(1:3)))", "20"),
        ("=AVERAGE(INDEX(B1:B3,{1,2}))", "15"),
        ("=AVERAGE(IF(TRUE,INDEX(B1:B3,{1,2})))", "15"),
        ("=OR(INDEX(B1:B3>15,{1,2}))", "TRUE"),
        ("=AND(INDEX(B1:B3>15,{1,2}))", "FALSE"),
        ("=AVERAGE(INDEX(C1:C2,ROW(C1)),3)", "3"),
    ] {
        assert_eq!(shown(formula), expected, "{formula}");
    }
}

#[test]
fn an_intersection_over_a_name_of_an_array_takes_its_first_value() {
    for (formula, expected) in [
        ("=AVERAGE(@Several)", "1"),
        ("=AVERAGE(Several)", "2"),
        ("=AND(@Flags)", "TRUE"),
        ("=AND(Flags)", "FALSE"),
    ] {
        assert_eq!(shown(formula), expected, "{formula}");
    }
}
