#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn simple_cases() {
    let mut model = new_empty_model();
    model._set("A1", "Brian Wiles");
    model._set("A2", "Jeden,dwa,trzy,cztery");

    model._set("B1", "=TEXTAFTER(A1, \" \")");
    model._set("B2", "=TEXTAFTER(A2, \",\")");
    model._set("C2", "=TEXTAFTER(A2, \",\", 2)");

    model._set("H1", "=TEXTBEFORE(A1, \" \")");
    model._set("H2", "=TEXTBEFORE(A2, \",\")");
    model._set("I2", "=_xlfn.TEXTBEFORE(A2, \",\", 2)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"Wiles");
    assert_eq!(model._get_text("B2"), *"dwa,trzy,cztery");
    assert_eq!(model._get_text("C2"), *"trzy,cztery");

    assert_eq!(model._get_text("H1"), *"Brian");
    assert_eq!(model._get_text("H2"), *"Jeden");
    assert_eq!(model._get_text("I2"), *"Jeden,dwa");
    assert_eq!(model._get_formula("I2"), *"=TEXTBEFORE(A2,\",\",2)");
}

#[test]
fn a_delimiter_of_more_bytes_than_the_text_is_not_longer_than_it() {
    let mut model = new_empty_model();
    for (row, name) in [(1, "TEXTBEFORE"), (2, "TEXTAFTER")] {
        model._set(
            &format!("A{row}"),
            &format!("={name}(\"a\",\"é\",1,0,0,\"none\")"),
        );
        model._set(
            &format!("B{row}"),
            &format!("={name}(\"a\",\"éé\",1,0,0,\"none\")"),
        );
    }

    model.evaluate();

    for row in [1, 2] {
        assert_eq!(model._get_text(&format!("A{row}")), *"none");
        assert_eq!(model._get_text(&format!("B{row}")), *"#VALUE!");
    }
}

#[test]
fn a_letter_that_takes_other_bytes_in_lower_case_moves_no_match() {
    let mut model = new_empty_model();
    for (cell, formula, text) in [
        ("A1", "=TEXTAFTER(\"ȺaXbX\",\"x\",1,1)", "bX"),
        ("A2", "=TEXTBEFORE(\"ȺaXbX\",\"x\",1,1)", "Ⱥa"),
        ("A3", "=TEXTAFTER(\"İİİ\",\"İ\",3,1)", ""),
        ("A4", "=TEXTBEFORE(\"İİİ\",\"İ\",-1,1)", "İİ"),
        ("B1", "=TEXTBEFORE(\"1 ΟΔΟΣ\",\"οδος\",1,1)", "1 "),
        ("B2", "=TEXTAFTER(\"οδος 1\",\"ΟΔΟΣ\",1,1)", " 1"),
        (
            "A5",
            "=TEXTAFTER(\"aXb\",\"x\",-10000000000,1,0,\"none\")",
            "none",
        ),
    ] {
        model._set(cell, formula);
        model.evaluate();
        assert_eq!(model._get_text(cell), *text, "{formula}");
    }
}

// By the page of Microsoft on each: a negative instance counts from the end.
#[test]
fn a_search_from_the_end_reaches_the_start_of_the_text() {
    let mut model = new_empty_model();
    for (arguments, before, after) in [
        ("\"aXb\",\"a\",-1", "", "Xb"),
        ("\"aXb\",\"a\",-2", "#N/A", "#N/A"),
        ("\"aXb\",\"X\",-1", "a", "b"),
        ("\"aXa\",\"a\",-1", "aX", ""),
        ("\"aXa\",\"a\",-2", "", "Xa"),
        // Delimiters of several letters, one of them the whole text.
        ("\"abXab\",\"ab\",-2", "", "Xab"),
        ("\"ab\",\"ab\",-1", "", ""),
        ("\"éaXb\",\"éa\",-1", "", "Xb"),
        ("\"😀Xb\",\"😀\",-1", "", "Xb"),
        // Without case.
        ("\"AXb\",\"a\",-1", "#N/A", "#N/A"),
        ("\"AXb\",\"a\",-1,1", "", "Xb"),
        // A delimiter that is there comes before the end of the text and if_not_found.
        ("\"aXb\",\"a\",-1,0,1", "", "Xb"),
        ("\"aXb\",\"c\",-1,0,1", "", "aXb"),
        ("\"aXb\",\"a\",-1,0,0,\"none\"", "", "Xb"),
        ("\"aXb\",\"c\",-1,0,0,\"none\"", "none", "none"),
        // An empty delimiter is found at the end at once.
        ("\"aXb\",\"\",-1", "aXb", ""),
    ] {
        model._set("A1", &format!("=TEXTBEFORE({arguments})"));
        model._set("A2", &format!("=TEXTAFTER({arguments})"));
        model.evaluate();
        assert_eq!(model._get_text("A1"), *before, "TEXTBEFORE({arguments})");
        assert_eq!(model._get_text("A2"), *after, "TEXTAFTER({arguments})");
    }
}

#[test]
fn search_counts_the_letters_of_the_text_and_not_of_its_lower_case() {
    let mut model = new_empty_model();
    model._set("A1", "=SEARCH(\"A\",\"İa\")");
    model._set("A2", "=SEARCH(\"a\",\"İaİA\",3)");
    model._set("A3", "=SEARCH(\"s?ς\",\"1 SaΣ\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"2");
    assert_eq!(model._get_text("A2"), *"4");
    assert_eq!(model._get_text("A3"), *"3");
}
