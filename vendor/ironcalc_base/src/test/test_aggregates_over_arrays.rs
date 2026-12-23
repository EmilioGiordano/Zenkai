#![allow(clippy::unwrap_used)]

use crate::model::Model;
use crate::test::util::new_empty_model;

fn model() -> Model<'static> {
    let mut model = new_empty_model();
    for (row, (key, amount, name)) in (1..).zip([
        ("1", "10", "box"),
        ("2", "20", "abc"),
        ("4", "30", "Xx"),
        ("8", "40", "1x"),
    ]) {
        model._set(&format!("E{row}"), key);
        model._set(&format!("F{row}"), amount);
        model._set(&format!("C{row}"), name);
    }
    model
}

// Every expression is read whole, as ARRAYTOTEXT writes it: shape, types and errors.
pub(super) fn check(cases: &[(&str, &str)]) {
    let mut model = model();
    for (row, (expression, _)) in (1..).zip(cases) {
        model._set(&format!("H{row}"), &format!("=ARRAYTOTEXT({expression},1)"));
    }
    model.evaluate();
    for (row, (expression, expected)) in (1..).zip(cases) {
        assert_eq!(
            model._get_text(&format!("H{row}")),
            *expected,
            "{expression}"
        );
    }
}

#[test]
fn averages_take_only_the_numbers_of_an_array() {
    check(&[
        ("AVERAGE({1,TRUE,3,\"9\"})", "2"),
        ("AVERAGE(IF({1,5,9}>4,{1,5,9}))", "7"),
        ("AVERAGE(IF(E1:E4>2,E1:E4))", "6"),
        ("AVERAGE({TRUE,FALSE})", "#DIV/0!"),
        // On its own a boolean does count.
        ("AVERAGE(TRUE,3)", "2"),
        ("MEDIAN({1,TRUE,5,\"x\"})", "3"),
        ("HARMEAN({2,TRUE,2})", "2"),
        ("GEOMEAN({4,TRUE,4})=GEOMEAN(4,4)", "TRUE"),
        ("SKEW({1,2,3,TRUE})", "0"),
        ("SKEW.P({1,2,3,TRUE})", "0"),
        ("KURT({1,2,3,4,TRUE})=KURT(1,2,3,4)", "TRUE"),
    ]);
}

#[test]
fn averagea_takes_the_numbers_and_texts_of_an_array() {
    check(&[
        ("AVERAGEA({1,2,3})", "2"),
        ("AVERAGEA({4,\"5\",TRUE,\"a\",\"\"})", "1"),
        ("AVERAGEA({TRUE,FALSE})", "#DIV/0!"),
        ("AVERAGEA(E1:E4>1)", "#DIV/0!"),
        ("AVERAGEA(E1:E4*2)", "7.5"),
        ("AVERAGEA(IF(E1:E4>2,E1:E4))", "6"),
        ("AVERAGEA({1,#DIV/0!,2})", "#DIV/0!"),
    ]);
}

#[test]
fn product_multiplies_the_numbers_of_an_array() {
    check(&[
        ("PRODUCT({2,3;4,5})", "120"),
        ("PRODUCT({2,TRUE,\"3\",5},2)", "20"),
        ("PRODUCT(E1:E4*1)", "64"),
        ("PRODUCT(IF(E1:E4>2,E1:E4))", "32"),
        ("PRODUCT({TRUE,\"x\"})", "0"),
        ("PRODUCT({2,#N/A})", "#N/A"),
        ("PRODUCT(1+{0.5,1})", "3"),
    ]);
}

#[test]
fn npv_discounts_the_numbers_of_an_array() {
    check(&[
        ("NPV(1,{2,4,8})", "3"),
        ("NPV(1,{2;4},8)", "3"),
        // A boolean or a text takes no period.
        ("NPV(1,{2,TRUE,\"x\",4,8})", "3"),
        ("NPV(1,F1:F4*1)", "16.25"),
        ("NPV(1,{2,#NUM!})", "#NUM!"),
        ("NPV({0,1,\"x\"},{2;4;8})", "{14,3,#VALUE!}"),
        ("NPV(1,\"4\",TRUE)", "2.25"),
        ("NPV(1,\"x\")", "#VALUE!"),
        // The cell of a text takes no period either.
        ("NPV(1,C1,4)", "2"),
    ]);
}

// INDEX and a name give the cell, so its text or boolean takes no period.
#[test]
fn npv_ignores_the_text_of_a_cell_reached_through_index_or_a_name() {
    let mut model = model();
    model._set("C3", "TRUE");
    for (name, address) in [
        ("word", "Sheet1!$C$1"),
        ("flag", "Sheet1!$C$3"),
        ("amount", "Sheet1!$E$3"),
        ("words", "Sheet1!$C$1:$C$3"),
    ] {
        model.new_defined_name(name, None, address).unwrap();
    }
    let cases = [
        ("NPV(1,INDEX(C1:C4,1),4)", "2"),
        ("NPV(1,INDEX(C1:C4,3),4)", "2"),
        ("NPV(1,(INDEX(C1:C4,1)),4)", "2"),
        ("NPV(1,word,4)", "2"),
        ("NPV(1,flag,4)", "2"),
        ("NPV(1,words,4)", "2"),
        ("NPV(1,amount,4)", "3"),
        ("NPV(1,INDEX(E1:E4,3),4)", "3"),
        ("NPV(1,INDEX(E1:F4,0,1))", "2"),
        ("NPV(1,INDEX({\"x\",4},1),4)", "#VALUE!"),
    ];
    for (row, (expression, _)) in (1..).zip(cases) {
        model._set(&format!("H{row}"), &format!("=ARRAYTOTEXT({expression},1)"));
    }
    model.evaluate();
    for (row, (expression, expected)) in (1..).zip(cases) {
        let shown = model._get_text(&format!("H{row}"));
        assert_eq!(shown, expected, "{expression}");
    }
}

// Each function in the first list gives one of its arguments, or a cell it finds, as a reference:
// the text or boolean of the cell takes no period, its number does, and one of its own counts.
// C1 holds a text, C2 a boolean, E3 a 4 and F1 an error.
#[test]
fn npv_tells_a_cell_a_choice_gives_from_a_value_of_its_own() {
    let mut model = model();
    model._set("C2", "TRUE");
    model._set("F1", "=1/0");
    let mut row = 0;
    let mut expected = Vec::new();
    for choice in [
        "IF(TRUE,?)",
        "IF(FALSE,1,?)",
        "IFS(FALSE,1,TRUE,?)",
        "SWITCH(2,1,8,2,?)",
        "SWITCH(3,1,8,?)",
        "CHOOSE(2,8,?)",
        "XLOOKUP(9,E1:E4,F1:F4,?)",
        "IF(TRUE,CHOOSE(1,SWITCH(1,1,?)))",
        "(IF(TRUE,(?)))",
    ] {
        for (value, result) in [
            ("C1", "2"),
            ("C2", "2"),
            ("E3", "3"),
            ("4", "3"),
            ("\"4\"", "3"),
            ("TRUE", "1.5"),
            ("\"x\"", "#VALUE!"),
        ] {
            row += 1;
            let formula = format!("=NPV(1,{},4)", choice.replace('?', value));
            model._set(&format!("H{row}"), &formula);
            model._set(&format!("I{row}"), &format!("=ARRAYTOTEXT(H{row},1)"));
            expected.push((row, formula, result));
        }
    }
    for (argument, result) in [
        // IFERROR and IFNA give the value of the cell, which counts as one of its own.
        ("IFERROR(C1,8)", "#VALUE!"),
        ("IFERROR(C2,8)", "1.5"),
        ("IFERROR(E3,8)", "3"),
        ("IFERROR(F1,C1)", "#VALUE!"),
        ("IFERROR(F1,4)", "3"),
        ("IFNA(C1,8)", "#VALUE!"),
        ("IFNA(C2,8)", "1.5"),
        ("IFNA(NA(),4)", "3"),
        ("IF(TRUE,IFERROR(C1,8))", "#VALUE!"),
        ("XLOOKUP(1,E1:E4,C1:C4)", "2"),
        ("XLOOKUP(2,E1:E4,C1:C4)", "2"),
        ("XLOOKUP(4,E1:E4,E1:E4)", "3"),
        ("XLOOKUP(1,{1,2},{\"x\",4})", "#VALUE!"),
        ("XLOOKUP(2,{1,2},{\"x\",4})", "3"),
    ] {
        row += 1;
        let formula = format!("=NPV(1,{argument},4)");
        model._set(&format!("H{row}"), &formula);
        model._set(&format!("I{row}"), &format!("=ARRAYTOTEXT(H{row},1)"));
        expected.push((row, formula, result));
    }
    model.evaluate();
    for (row, formula, result) in expected {
        assert_eq!(model._get_text(&format!("I{row}")), result, "{formula}");
    }
}

// What a choice gives in any other place stays the value of the cell.
#[test]
fn a_choice_gives_the_value_of_a_cell_to_other_functions() {
    check(&[
        ("IFERROR(OFFSET(C1,0,0),1)", "{\"box\"}"),
        ("IFERROR(OFFSET(E1,2,0),1)+1", "{5}"),
        ("LEN(XLOOKUP(1,E1:E4,C1:C4))", "3"),
        ("XLOOKUP(4,E1:E4,F1:F4)*2", "60"),
        ("XLOOKUP(9,E1:E4,F1:F4,C1)", "\"box\""),
        ("CHOOSE(2,1,E3)+1", "{5}"),
    ]);
}

#[test]
fn concat_joins_an_array_row_by_row() {
    check(&[
        ("CONCAT({\"a\",\"b\";\"c\",\"d\"})", "\"abcd\""),
        ("CONCAT({1,TRUE;\"x\",0.5},\"!\")", "\"1TRUEx0.5!\""),
        ("CONCAT(E1:E4&\"-\")", "\"1-2-4-8-\""),
        ("CONCAT(IF(E1:E4>2,C1:C4,\"\"))", "\"Xx1x\""),
        ("CONCAT({\"a\",#N/A})", "#N/A"),
        ("CONCAT(REPT(\"a\",32767)&{\"\",\"\"})", "#VALUE!"),
    ]);
}

#[test]
fn textjoin_joins_an_array_row_by_row() {
    check(&[
        ("TEXTJOIN(\",\",TRUE,{1,2;3,4})", "\"1,2,3,4\""),
        (
            "TEXTJOIN(\",\",TRUE,{\"a\",\"\",TRUE},\"z\")",
            "\"a,TRUE,z\"",
        ),
        ("TEXTJOIN(\",\",FALSE,{\"a\",\"\",\"b\"})", "\"a,,b\""),
        (
            "TEXTJOIN(\", \",TRUE,IF(E1:E4>1,C1:C4,\"\"))",
            "\"abc, Xx, 1x\"",
        ),
        ("TEXTJOIN(\",\",TRUE,{\"a\",#REF!})", "#REF!"),
        (
            "TEXTJOIN({\",\",\"-\"},TRUE,{\"a\",\"b\",\"c\",\"d\"})",
            "\"a,b-c,d\"",
        ),
        ("TEXTJOIN(C1:C2,TRUE,1,2,3)", "\"1box2abc3\""),
    ]);
}

#[test]
fn large_and_small_answer_once_per_position() {
    check(&[
        ("LARGE(E1:E4,{1,2,3})", "{8,4,2}"),
        ("SMALL(E1:E4,{1;3})", "{1;4}"),
        ("SUM(LARGE(E1:E4,{1,2}))", "12"),
        ("LARGE({5,TRUE,\"9\",7},{1,2,3})", "{7,5,#NUM!}"),
        ("SMALL(E1:E4,{0,1.9,\"2\",TRUE,#N/A})", "{#NUM!,1,2,1,#N/A}"),
        ("AVERAGE(SMALL(E1:E4,ROW(E1:E2)))", "1.5"),
        ("LARGE(E1:E4,2)", "4"),
        ("LARGE({TRUE,1,2},1)", "2"),
        ("LARGE({1,#DIV/0!},1)", "#DIV/0!"),
    ]);
}

#[test]
fn row_and_column_number_every_line_of_a_reference() {
    check(&[
        ("ROW(E2:F4)", "{2;3;4}"),
        ("COLUMN(E2:G4)", "{5,6,7}"),
        ("ROW(E2:G2)", "2"),
        ("COLUMN(E2:E4)", "5"),
        ("ROW(1:3)", "{1;2;3}"),
        ("COLUMN(B:D)", "{2,3,4}"),
        ("ROW(INDIRECT(\"1:3\"))", "{1;2;3}"),
        ("COLUMN(OFFSET(A1,0,0,1,3))", "{1,2,3}"),
        ("SUM(LARGE(E1:E4,ROW(1:3)))", "14"),
        ("SUM(LARGE(E1:E4,ROW(INDIRECT(\"1:\"&2))))", "12"),
        ("SUM(SMALL(E1:E4,COLUMN(A1:C1)))", "7"),
        ("MAX((E1:E4>1)*ROW(E1:E4))", "4"),
    ]);
}

// Excel does not accept these formulas, so an array is an error and never a silent count.
#[test]
fn subtotal_counts_no_array() {
    check(&[
        ("SUBTOTAL(2,E1:E4)", "4"),
        // An array of functions is taken, one total for each.
        ("SUBTOTAL({9,2},E1:E4)", "{15,4}"),
        ("SUBTOTAL(2,E1:E4*1)", "#N/IMPL!"),
        ("SUBTOTAL(102,{1,2})", "#N/IMPL!"),
        ("SUBTOTAL(9,{1,2})", "#N/IMPL!"),
    ]);
}

#[test]
fn countblank_counts_no_array() {
    check(&[
        ("COUNTBLANK(E1:E6)", "2"),
        ("COUNTBLANK({1,\"\"})", "#VALUE!"),
        ("COUNTBLANK(E1:E6&\"\")", "#VALUE!"),
    ]);
}

#[test]
fn the_functions_ending_in_a_skip_what_is_not_a_number_in_an_array() {
    check(&[
        ("MAXA({-1,TRUE})", "-1"),
        ("MAXA({-1,\"a\"})", "-1"),
        ("MINA({5,TRUE})", "5"),
        ("MINA({5,\"a\"})", "5"),
        ("STDEVA({1,\"5\",TRUE,\"a\"})", "#DIV/0!"),
        ("STDEVPA({1,TRUE,3})", "1"),
        ("VARA({1,TRUE,3})", "2"),
        ("VARPA({1,\"a\",3})", "1"),
    ]);
}
