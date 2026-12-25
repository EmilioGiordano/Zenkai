#![allow(clippy::unwrap_used)]

use crate::arithmetic::{BYTES_PER_ELEMENT, MAX_TEXT_ARRAY_BYTES};
use crate::test::util::new_empty_model;

const CELLS: &[(&str, &str)] = &[
    ("A1", "1"),
    ("A2", "x1"),
    ("A3", "TRUE"),
    ("A5", "=\"\""),
    ("A6", "=NA()"),
    ("A7", "=1/0"),
    ("A8", "'5"),
    ("B1", "1"),
    ("B2", "2"),
    ("B3", "3"),
    ("C1", "box"),
    ("C2", "abc"),
    ("C3", "Xx"),
    ("C4", "1x"),
];

// Every expression is read whole, as ARRAYTOTEXT writes it: shape, types and errors.
fn check(cases: &[(&str, &str)]) {
    let mut model = new_empty_model();
    for (cell, value) in CELLS {
        model._set(cell, value);
    }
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
fn is_functions_answer_for_every_element() {
    check(&[
        (
            "ISNUMBER(A1:A8)",
            "{TRUE;FALSE;FALSE;FALSE;FALSE;FALSE;FALSE;FALSE}",
        ),
        (
            "ISTEXT(A1:A8)",
            "{FALSE;TRUE;FALSE;FALSE;TRUE;FALSE;FALSE;TRUE}",
        ),
        (
            "ISNONTEXT(A1:A8)",
            "{TRUE;FALSE;TRUE;TRUE;FALSE;TRUE;TRUE;FALSE}",
        ),
        (
            "ISLOGICAL(A1:A8)",
            "{FALSE;FALSE;TRUE;FALSE;FALSE;FALSE;FALSE;FALSE}",
        ),
        (
            "ISERROR(A1:A8)",
            "{FALSE;FALSE;FALSE;FALSE;FALSE;TRUE;TRUE;FALSE}",
        ),
        (
            "ISERR(A1:A8)",
            "{FALSE;FALSE;FALSE;FALSE;FALSE;FALSE;TRUE;FALSE}",
        ),
        (
            "ISNA(A1:A8)",
            "{FALSE;FALSE;FALSE;FALSE;FALSE;TRUE;FALSE;FALSE}",
        ),
        ("ISNUMBER({1,\"a\";TRUE,2})", "{TRUE,FALSE;FALSE,TRUE}"),
        ("ISNUMBER(A1:A3*1)", "{TRUE;FALSE;TRUE}"),
        ("ISERROR(1/(B1:B3-2))", "{FALSE;TRUE;FALSE}"),
        ("ISNUMBER(A1)", "TRUE"),
        ("ISERROR(A7)", "TRUE"),
    ]);
}

#[test]
fn a_cell_or_an_argument_without_content_is_blank() {
    check(&[
        (
            "ISBLANK(A1:A8)",
            "{FALSE;FALSE;FALSE;TRUE;FALSE;FALSE;FALSE;FALSE}",
        ),
        ("ISBLANK(A4)", "TRUE"),
        ("ISBLANK(A5)", "FALSE"),
        ("ISBLANK({\"\",1})", "{FALSE,FALSE}"),
        ("ISBLANK(IF(TRUE,))", "TRUE"),
    ]);
}

#[test]
fn isformula_answers_for_every_cell() {
    check(&[
        ("ISFORMULA(A4:A7)", "{FALSE;TRUE;TRUE;TRUE}"),
        ("ISFORMULA(A5:B6)", "{TRUE,FALSE;TRUE,FALSE}"),
        ("SUMPRODUCT(--ISFORMULA(A1:A8))", "3"),
        ("ISFORMULA(A5)", "TRUE"),
        ("ISFORMULA(A1)", "FALSE"),
        ("ISFORMULA(A:Z)", "#VALUE!"),
    ]);
}

// The error of a range too large to hold is the result, not a value ISERROR may answer for.
#[test]
fn a_range_too_large_is_an_error_even_for_iserror() {
    let mut model = new_empty_model();
    model._set("Z1", "=ISERROR(A1:Y1048576)");
    model._set("Z2", "=SUMPRODUCT(--ISBLANK(A:A))");
    model.evaluate();
    assert_eq!(model._get_text("Z1"), "#VALUE!");
    assert_eq!(model._get_text("Z2"), "1048576");
}

#[test]
fn typed_functions_over_a_range_spill() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "x");
    model._set("C1", "=ISNUMBER(A1:A2)");
    model._set("D1", "=ISNUMBER(A1)");
    model.evaluate();
    assert_eq!(model._get_text("C1"), "TRUE");
    assert_eq!(model._get_text("C2"), "FALSE");
    assert!(model._get_cell("C1").dynamic_range().is_some());
    assert!(model._get_cell("D1").dynamic_range().is_none());
}

// N and T read the first cell of a range and every element of the array a plus makes of it.
#[test]
fn a_plus_makes_an_array_of_a_range() {
    check(&[
        ("N(+B1:B3)", "{1;2;3}"),
        ("T(+C1:C3)", "{\"box\";\"abc\";\"Xx\"}"),
        ("T(+A1:A3)", "{\"\";\"x1\";\"\"}"),
        ("SUM(+B1:B3)", "6"),
        ("+B2", "2"),
    ]);
}

#[test]
fn isodd_and_iseven_answer_for_every_element() {
    check(&[
        // A range is refused, the array a plus makes of it is not.
        ("ISODD(B1:B3)", "#VALUE!"),
        ("ISEVEN(B1:B3)", "#VALUE!"),
        ("SUMPRODUCT(--ISODD(B1:B3))", "#VALUE!"),
        ("ISODD(+B1:B3)", "{TRUE;FALSE;TRUE}"),
        ("ISEVEN(+B1:B3)", "{FALSE;TRUE;FALSE}"),
        ("SUMPRODUCT(--ISODD(+B1:B3))", "2"),
        ("ISODD(B1:B3*1)", "{TRUE;FALSE;TRUE}"),
        ("ISODD({-3,2.9,\"5\"})", "{TRUE,FALSE,TRUE}"),
        (
            "ISEVEN(+A1:A8)",
            "{FALSE;#VALUE!;#VALUE!;TRUE;#VALUE!;#N/A;#DIV/0!;FALSE}",
        ),
        ("ISODD(3)", "TRUE"),
        ("ISODD(A3)", "#VALUE!"),
    ]);
}

#[test]
fn error_type_gives_the_number_of_every_error() {
    check(&[
        ("ERROR.TYPE(A5:A8)", "{#N/A;7;2;#N/A}"),
        ("ERROR.TYPE({#VALUE!,1,#NUM!})", "{3,#N/A,6}"),
        ("ERROR.TYPE(A7)", "2"),
        ("ERROR.TYPE(B1)", "#N/A"),
    ]);
}

// Excel gives N and T of a range from its first cell only, and of an array element by element.
#[test]
fn n_and_t_read_the_first_cell_of_a_range() {
    check(&[
        ("N(B2:B3)", "2"),
        ("N(B1:B3*1)", "{1;2;3}"),
        ("N({1,\"a\";TRUE,FALSE})", "{1,0;1,0}"),
        ("SUMPRODUCT(N(B1:B3))", "1"),
        ("SUMPRODUCT(N(B1:B3>1))", "2"),
        ("N(A6:A7)", "#N/A"),
        ("N(-B1:B3)", "{-1;-2;-3}"),
        ("T(A2:A5)", "\"x1\""),
        ("T(B1:B3)", "\"\""),
        ("T({\"a\",1,TRUE})", "{\"a\",\"\",\"\"}"),
        ("T(A7)", "#DIV/0!"),
    ]);
}

#[test]
fn n_of_a_range_stays_a_plain_formula() {
    let mut model = new_empty_model();
    model._set("A1", "4");
    model._set("C1", "=N(A1:A2)");
    model._set("D1", "=N(A1:A2*2)");
    model._set("E1", "=N(-A1:A2)");
    model.evaluate();
    assert_eq!(model._get_text("E1"), "-4");
    assert!(model._get_cell("E1").dynamic_range().is_some());
    assert_eq!(model._get_text("C1"), "4");
    assert_eq!(model._get_text("D1"), "8");
    assert!(model._get_cell("C1").dynamic_range().is_none());
    assert!(model._get_cell("D1").dynamic_range().is_some());
}

#[test]
fn not_answers_for_every_element() {
    check(&[
        ("NOT(B1:B3>1)", "{TRUE;FALSE;FALSE}"),
        ("NOT({0,2,\"true\",\"x\"})", "{TRUE,FALSE,FALSE,#VALUE!}"),
        ("NOT(A6:A7)", "{#N/A;#DIV/0!}"),
        ("SUM(--NOT(B1:B3>1))", "1"),
        ("AND(NOT(B1:B3>5))", "TRUE"),
        ("NOT(A4)", "TRUE"),
    ]);
}

#[test]
fn find_and_search_look_in_every_element() {
    check(&[
        ("SEARCH(\"x\",C1:C5)", "{3;#VALUE!;1;2;#VALUE!}"),
        ("FIND(\"x\",C1:C5)", "{3;#VALUE!;2;2;#VALUE!}"),
        ("SEARCH(\"?x\",C1:C4)", "{2;#VALUE!;1;1}"),
        ("SEARCH({\"b\",\"x\"},C1:C2)", "{1,3;2,#VALUE!}"),
        ("FIND(\"x\",\"xax\",{1,2,4})", "{1,3,#VALUE!}"),
        ("SEARCH(\"x\",A6:A7)", "{#N/A;#DIV/0!}"),
        ("SEARCHB(\"x\",C3:C4)", "{1;2}"),
        ("SUMPRODUCT(--ISNUMBER(SEARCH(\"x\",C1:C5)))", "3"),
        ("SUMPRODUCT(--ISNUMBER(FIND({\"b\",\"c\"},C1:C5)))", "3"),
        ("IFERROR(SEARCH(\"x\",C1:C3),0)", "{3;0;1}"),
        ("SEARCH(\"x\",C1)", "3"),
    ]);
}

// Where the shapes do not fit Excel gives #N/A.
#[test]
fn shapes_that_do_not_fit_give_na() {
    check(&[
        ("SEARCH({\"b\";\"x\"},C1:C4)", "{1;#VALUE!;#N/A;#N/A}"),
        ("FIND({\"b\",\"x\"},C1:D1)", "{1,#VALUE!}"),
    ]);
}

#[test]
fn len_trim_and_unicode_read_every_element() {
    check(&[
        ("LEN(A1:A8)", "{1;2;4;0;0;#N/A;#DIV/0!;1}"),
        ("LENB(C1:C2)", "{3;3}"),
        ("SUMPRODUCT(LEN(C1:C4))", "10"),
        ("TRIM({\" a  b \",\"c\"})", "{\"a b\",\"c\"}"),
        ("TRIM(A4:A6)", "{\"\";\"\";#N/A}"),
        ("UNICODE({\"a\",\"\",1})", "{97,#VALUE!,49}"),
        ("LEN(C1)", "3"),
    ]);
}

#[test]
fn value_and_exact_read_every_element() {
    check(&[
        (
            "VALUE({\"5\",\"$1\",\"x\",7,TRUE})",
            "{5,1,#VALUE!,7,#VALUE!}",
        ),
        ("VALUE(A4:A8)", "{0;#VALUE!;#N/A;#DIV/0!;5}"),
        ("EXACT(C1:C3,\"box\")", "{TRUE;FALSE;FALSE}"),
        ("EXACT(B1:B3,{1;\"2\";4})", "{TRUE;TRUE;FALSE}"),
        ("SUMPRODUCT(--EXACT(C1:C4,\"Xx\"))", "1"),
        ("VALUE(A8)", "5"),
    ]);
}

#[test]
fn substitute_reads_every_element() {
    check(&[
        (
            "SUBSTITUTE(C1:C3,\"x\",\"yy\")",
            "{\"boyy\";\"abc\";\"Xyy\"}",
        ),
        (
            "SUBSTITUTE(\"aXbXc\",\"X\",{\"1\",\"2\"},{2;1})",
            "{\"aXb1c\",\"aXb2c\";\"a1bXc\",\"a2bXc\"}",
        ),
        (
            "SUMPRODUCT(LEN(C1:C4)-LEN(SUBSTITUTE(C1:C4,\"x\",\"\")))",
            "3",
        ),
        ("SUBSTITUTE(\"a\",\"a\",\"b\",{0,1})", "{#VALUE!,\"b\"}"),
        ("SUBSTITUTE(\"a\",\"b\")", "#ERROR!"),
    ]);
}

// 16,384 results of 16,384 bytes, node included, fill the 256 MiB an array may hold; one more
// is refused.
#[test]
fn an_array_of_results_stops_at_the_byte_cap() {
    assert_eq!(16_384 * 16_384, MAX_TEXT_ARRAY_BYTES);
    let length = 16_384 - BYTES_PER_ELEMENT;
    let mut model = new_empty_model();
    model._set(
        "A1",
        &format!(r#"=COUNTA(SUBSTITUTE(REPT("x",{length}),"y",SEQUENCE(16384)))"#),
    );
    model._set(
        "B1",
        &format!(r#"=SUBSTITUTE(REPT("x",{length}),"y",SEQUENCE(16385))"#),
    );
    model.evaluate();
    assert_eq!(model._get_text("A1"), "16384");
    assert_eq!(model._get_text("B1"), "#VALUE!");
}

// A text read for each element is not held for each: only the results count toward the cap.
#[test]
fn a_long_text_read_for_every_element_does_not_count_toward_the_cap() {
    assert!(32_000 * 16_000 > MAX_TEXT_ARRAY_BYTES);
    let mut model = new_empty_model();
    model._set("A1", r#"=COUNTA(EXACT(REPT("x",32000),SEQUENCE(16000)))"#);
    model.evaluate();
    assert_eq!(model._get_text("A1"), "16000");
}

// Excel gives a number at most 15 digits wherever it is read as a text.
#[test]
fn a_number_read_as_a_text_has_fifteen_digits() {
    check(&[
        ("LEN(0.1+0.2)", "3"),
        ("LEN(-0.1-0.2)", "4"),
        ("LEN(1/3)", "17"),
        ("LEN({0.1,0.2}+0.2)", "{3,3}"),
        ("LEN(\"\"&(0.1+0.2))", "3"),
        ("(0.1+0.2)&\"\"", "\"0.3\""),
        ("({0.1,0.2}+0.2)&\"x\"", "{\"0.3x\",\"0.4x\"}"),
        ("LEFT(0.1+0.2,9)", "\"0.3\""),
        ("RIGHT(0.1+0.2,2)", "\".3\""),
        ("UPPER(0.1+0.2)", "\"0.3\""),
        ("CONCAT(0.1+0.2,\"x\")", "\"0.3x\""),
        ("CONCATENATE(0.1+0.2,\"x\")", "\"0.3x\""),
        ("TEXTJOIN(\"-\",TRUE,0.1+0.2,1)", "\"0.3-1\""),
        ("TEXTSPLIT(\"a0.3b\",0.1+0.2)", "{\"a\",\"b\"}"),
        ("LEN(123456.789)", "10"),
        ("LEN(100000)", "6"),
    ]);
}
