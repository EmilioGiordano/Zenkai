#![allow(clippy::unwrap_used)]

use crate::{
    expressions::{
        parser::{static_analysis::add_implicit_intersection, stringify::to_english_string},
        types::CellReferenceRC,
    },
    test::util::new_empty_model,
    Model,
};

// The answers over D1:D4, A1:C3 and the database are the ones Excel 2021 gives on this sheet.
fn model_with_cells() -> Model<'static> {
    let mut model = new_empty_model();
    for (cell, value) in [
        ("A1", "abc"),
        ("A2", "defg"),
        ("A3", "x"),
        ("B1", "=1+1"),
        ("B2", "=A1&\"z\""),
        ("B3", "5"),
        ("C1", "2"),
        ("C2", "3"),
        ("D1", "address"),
        ("D2", "row"),
        ("D3", "recalc"),
        ("D4", "numfile"),
        ("F1", "Kind"),
        ("F2", "a"),
        ("F3", "a"),
        ("G1", "N"),
        ("G2", "1"),
        ("G3", "2"),
        ("I1", "Kind"),
        ("I2", "a"),
        ("K1", "N"),
        ("K2", "Kind"),
    ] {
        model._set(cell, value);
    }
    model
}

// Every formula is typed in row 1 of a column of its own; what it spills is read below and
// beside it, up to the first empty row.
fn check(cases: &[(&str, &[&[&str]])]) {
    for (formula, expected) in cases {
        let mut model = model_with_cells();
        model._set("N1", formula);
        model.evaluate();
        let shown: Vec<Vec<String>> = (1..=expected.len())
            .map(|row| {
                ["N", "O", "P"]
                    .iter()
                    .take(expected[0].len())
                    .map(|column| model._get_text(&format!("{column}{row}")))
                    .collect()
            })
            .collect();
        assert_eq!(shown, *expected, "{formula}");
        let next = format!("N{}", expected.len() + 1);
        assert_eq!(model._get_text(&next), "", "{formula}");
    }
}

#[test]
fn the_functions_that_count_bytes_spill_over_a_range() {
    check(&[
        ("=LEFTB(A1:A3,2)", &[&["ab"], &["de"], &["x"]]),
        ("=RIGHTB(A1:A3,2)", &[&["bc"], &["fg"], &["x"]]),
        ("=MIDB(A1:A3,2,2)", &[&["bc"], &["ef"], &[""]]),
        ("=LEFTB(\"hello\",{1,2,3})", &[&["h", "he", "hel"]]),
    ]);
}

#[test]
fn formulatext_gives_the_formula_of_each_cell() {
    check(&[
        (
            "=FORMULATEXT(B1:B3)",
            &[&["=1+1"], &["=A1&\"z\""], &["#N/A"]],
        ),
        (
            "=FORMULATEXT(B1:C2)",
            &[&["=1+1", "#N/A"], &["=A1&\"z\"", "#N/A"]],
        ),
    ]);
    let mut model = model_with_cells();
    model._set("N1", "=FORMULATEXT(B:B)");
    model.evaluate();
    let first = ["N1", "N2", "N3", "N4"].map(|cell| model._get_text(cell));
    assert_eq!(first, ["=1+1", "=A1&\"z\"", "#N/A", "#N/A"]);
}

#[test]
fn a_plain_formulatext_gives_the_first_cell() {
    let mut model = model_with_cells();
    let context = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 2,
        column: 14,
    };
    let mut node = model.parser.parse("FORMULATEXT(B1:B3)", &context);
    add_implicit_intersection(&mut node, true);
    let formula = to_english_string(&node, &context);
    assert_eq!(formula, "@FORMULATEXT(B1:B3)");
    model._set("N2", &format!("={formula}"));
    model.evaluate();
    assert_eq!(model._get_text("N2"), "=1+1");
    assert_eq!(model._get_text("N3"), "");
}

#[test]
fn munit_over_several_sizes_gives_the_corner_of_each_matrix() {
    check(&[
        ("=MUNIT(C1:C2)", &[&["1"], &["1"]]),
        ("=MUNIT({2,3})", &[&["1", "1"]]),
        ("=MUNIT(C1)", &[&["1", "0"], &["0", "1"]]),
    ]);
}

#[test]
fn cell_and_info_answer_each_question() {
    check(&[
        ("=CELL(D1:D2,A1)", &[&["$A$1"], &["1"]]),
        ("=CELL({\"address\",\"row\"},A1)", &[&["$A$1", "1"]]),
        ("=INFO(D3:D4)", &[&["Automatic"], &["1"]]),
        ("=INFO({\"recalc\",\"numfile\"})", &[&["Automatic", "1"]]),
    ]);
}

// The reference is not a value, whichever function gives it.
#[test]
fn cell_asks_every_question_about_the_same_reference() {
    check(&[
        (
            "=CELL({\"address\",\"row\"},INDEX(A1:A3,2))",
            &[&["$A$2", "2"]],
        ),
        ("=CELL({\"address\",\"row\"},A2:A3)", &[&["$A$2", "2"]]),
        ("=CELL({\"address\",\"row\"},X50)", &[&["$X$50", "50"]]),
    ]);
}

#[test]
fn a_database_function_takes_a_list_of_fields_and_refuses_a_range() {
    check(&[
        ("=DSUM(F1:G3,K1:K2,I1:I2)", &[&["#VALUE!"]]),
        ("=DCOUNTA(F1:G3,{\"N\",\"Kind\"},I1:I2)", &[&["2", "2"]]),
        ("=DSUM(F1:G3,K1:K1,I1:I2)", &[&["3"]]),
    ]);
}

// A blank row of criteria lets every row through, also where nothing is below it.
#[test]
fn a_list_of_fields_keeps_the_blank_criteria() {
    let mut model = model_with_cells();
    // Without the blank row only the first of the two rows counts, as in N3.
    model._set("F3", "b");
    model._set("I3", "c");
    model._set("I4", "c");
    model._set("N1", "=DCOUNTA(F1:G3,\"N\",I1:I9)");
    model._set("N2", "=DCOUNTA(F1:G9,{\"N\",\"Kind\"},I1:I9)");
    model._set("N3", "=DCOUNTA(F1:G9,{\"N\",\"Kind\"},I1:I2)");
    model.evaluate();
    assert_eq!(model._get_text("N1"), "2");
    assert_eq!(["N2", "O2"].map(|cell| model._get_text(cell)), ["2", "2"]);
    assert_eq!(["N3", "O3"].map(|cell| model._get_text(cell)), ["1", "1"]);
}

// `@` takes the cell of its row from a range, and leaves a reference to one cell as it is.
#[test]
fn formulatext_reads_the_cell_an_intersection_gives() {
    let mut model = model_with_cells();
    model._set("N1", "=FORMULATEXT(@B1)");
    model._set("O2", "=FORMULATEXT(@OFFSET(B1,0,0,3,1))");
    model._set("P1", "=FORMULATEXT(@INDIRECT(\"B2\"))");
    model._set("Q2", "=FORMULATEXT(@B1:B3)");
    model._set("R9", "=FORMULATEXT(@B1:B3)");
    model.evaluate();
    let shown = ["N1", "O2", "P1", "Q2", "R9"].map(|cell| model._get_text(cell));
    let z = "=A1&\"z\"";
    assert_eq!(shown, ["=1+1", z, z, z, "#VALUE!"]);
}

// A whole column is more than an array may hold; the `@` needs only its first cell.
#[test]
fn a_plain_formulatext_reads_only_the_first_cell_of_whole_columns() {
    let mut model = model_with_cells();
    model._set("N2", "=@FORMULATEXT(B:M)");
    model.evaluate();
    assert_eq!(model._get_text("N2"), "=1+1");
}

// Read whole, these columns are more cells than one formula may read.
#[test]
fn a_list_of_fields_reads_only_the_used_rows_of_whole_columns() {
    check(&[("=DCOUNTA(F:G,{\"N\",\"Kind\"},I:I)", &[&["2", "2"]])]);
}

// How Excel shows these plain formulas of a file, where its `@` go.
#[test]
fn a_plain_formula_takes_its_intersections_where_excel_puts_them() {
    let mut model = model_with_cells();
    let context = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 2,
        column: 14,
    };
    for (formula, expected) in [
        ("DSUM(F1:G3,K1:K2,I1:I2)", "DSUM(F1:G3,K1:K2,I1:I2)"),
        ("LEN(FORMULATEXT(B1:B3))", "LEN(@FORMULATEXT(B1:B3))"),
        (
            "SUM(LEN(FORMULATEXT(B1:B3)))",
            "SUM(LEN(@FORMULATEXT(B1:B3)))",
        ),
        ("LEFTB(A1:A3,2)", "LEFTB(@A1:A3,2)"),
        ("ISFORMULA(A1:A3)", "@ISFORMULA(A1:A3)"),
        (
            "ISFORMULA(OFFSET(B1,0,0,3,1))",
            "@ISFORMULA(OFFSET(B1,0,0,3,1))",
        ),
        ("ISFORMULA(B1)", "ISFORMULA(B1)"),
    ] {
        let mut node = model.parser.parse(formula, &context);
        add_implicit_intersection(&mut node, true);
        assert_eq!(to_english_string(&node, &context), expected);
    }
}

// Evaluated for each question, the innermost reference would be read 16 million times.
#[test]
fn cell_evaluates_its_reference_once() {
    let mut model = model_with_cells();
    let nested = (0..24).fold("A1".to_string(), |reference, _| {
        format!("INDEX(A1:A3,COLUMNS(CELL({{\"row\",\"col\"}},{reference})))")
    });
    model._set("N1", &format!("=CELL({{\"row\",\"col\"}},{nested})"));
    model.evaluate();
    assert_eq!(["N1", "O1"].map(|cell| model._get_text(cell)), ["2", "1"]);
    check(&[(
        "=CELL({\"row\",\"col\"},LAMBDA(x,x))",
        &[&["#VALUE!", "#VALUE!"]],
    )]);
}
