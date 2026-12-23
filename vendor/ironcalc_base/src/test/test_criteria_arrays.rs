#![allow(clippy::unwrap_used)]

use crate::model::Model;
use crate::test::util::new_empty_model;

fn model() -> Model<'static> {
    let mut model = new_empty_model();
    for (row, (key, amount, name)) in (1..).zip([
        ("1", "10", "box"),
        ("2", "20", "abc"),
        ("2", "30", "Xx"),
        ("4", "40", "1x"),
    ]) {
        model._set(&format!("E{row}"), key);
        model._set(&format!("F{row}"), amount);
        model._set(&format!("C{row}"), name);
    }
    model
}

// Every expression is read whole, as ARRAYTOTEXT writes it: shape, types and errors.
fn check(cases: &[(&str, &str)]) {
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
fn countif_counts_once_per_criterion() {
    check(&[
        ("COUNTIF(E1:E4,{1,2,9})", "{1,2,0}"),
        ("COUNTIF(E1:E4,{1;2})", "{1;2}"),
        ("COUNTIF(E1:E4,E1:E4)", "{1;2;2;1}"),
        ("COUNTIF(E1:E4,E1:E4*2)", "{2;1;1;0}"),
        ("COUNTIF(E1:E4,{\">1\",\"<=2\"})", "{3,3}"),
        ("COUNTIF(C1:C4,{\"*x*\",\"abc\",\"ABC\"})", "{3,1,1}"),
        ("SUMPRODUCT(1/COUNTIF(E1:E4,E1:E4))", "3"),
        ("SUM(COUNTIF(E1:E4,{1,2}))", "3"),
        ("COUNTIF(E1:E4,2)", "2"),
        ("COUNTIF(E1:E4,E2:E2)", "2"),
        // A blank criterion looks for 0.
        ("COUNTIF(E1:E4,G1:G2)", "{0;0}"),
        ("COUNTIF(E1:E4,{#N/A,1})", "{0,1}"),
    ]);
}

#[test]
fn countifs_broadcasts_its_criteria() {
    check(&[
        ("COUNTIFS(E1:E4,{1,2},F1:F4,\">10\")", "{0,2}"),
        ("COUNTIFS(E1:E4,{1,2},F1:F4,{10,20})", "{1,1}"),
        ("COUNTIFS(E1:E4,{1,2},F1:F4,{10;20;30})", "{1,0;0,1;0,1}"),
        ("COUNTIFS(E1:E4,{1,2},F1:F4,{10,20,30})", "{1,1,0}"),
        ("SUM(COUNTIFS(E1:E4,{1,2},F1:F4,\"<30\"))", "2"),
    ]);
}

// Repeated criteria are answered from the first: a full read each would take minutes here.
#[test]
fn a_whole_column_counts_its_own_values() {
    let mut model = new_empty_model();
    for row in 1..=3000 {
        model._set(&format!("A{row}"), if row % 3 == 0 { "0.5" } else { "x" });
    }
    model._set("C1", "=SUM(COUNTIF(A:A,A:A))");
    model._set(
        "C2",
        "=SUMPRODUCT((A1:A3000<>\"\")/COUNTIF(A1:A3000,A1:A3000))",
    );
    model.evaluate();
    assert_eq!(model._get_text("C1"), "5000000");
    assert_eq!(model._get_text("C2"), "2");
}

#[test]
fn typed_criteria_spill_only_over_several_cells() {
    let mut model = model();
    model._set("H1", "=COUNTIF(E1:E4,E1:E4)");
    model._set("I1", "=COUNTIF(E1:E4,E2)");
    model._set("J1", "=COUNTIFS(E1:E4,E1:E2,F1:F4,\">5\")");
    model.evaluate();
    assert_eq!(model._get_text("H4"), "1");
    assert_eq!(model._get_text("J2"), "2");
    assert!(model._get_cell("H1").dynamic_range().is_some());
    assert!(model._get_cell("J1").dynamic_range().is_some());
    assert!(model._get_cell("I1").dynamic_range().is_none());
}

#[test]
fn sumifs_sums_once_per_criterion() {
    check(&[
        ("SUMIFS(F1:F4,E1:E4,{1,2,9})", "{10,50,0}"),
        ("SUMIFS(F1:F4,E1:E4,E1:E2)", "{10;50}"),
        (
            "SUMIFS(F1:F4,E1:E4,{1,2},F1:F4,{\">15\";\"<25\"})",
            "{0,50;10,20}",
        ),
        ("SUM(SUMIFS(F1:F4,E1:E4,{1,2}))", "60"),
        ("SUMIF(E1:E4,{1,2},F1:F4)", "{10,50}"),
        ("SUMIF(E1:E4,E2:E2,F1:F4)", "50"),
        ("SUMIFS(F1:F4,E1:E4,2)", "50"),
    ]);
}

// Only the total of the criterion that meets the error is one.
#[test]
fn an_error_in_the_sum_range_stays_in_its_criterion() {
    let mut model = model();
    model._set("F1", "=1/0");
    model._set("H1", "=SUMIFS(F1:F4,E1:E4,{1,2})");
    model.evaluate();
    assert_eq!(model._get_text("H1"), "#DIV/0!");
    assert_eq!(model._get_text("I1"), "50");
}

#[test]
fn averageif_averages_once_per_criterion() {
    check(&[
        ("AVERAGEIF(E1:E4,{1,2,9},F1:F4)", "{10,25,#DIV/0!}"),
        ("AVERAGEIF(E1:E4,{1;\">1\"})", "{1;2.6666666666666665}"),
        ("AVERAGEIFS(F1:F4,E1:E4,E1:E2)", "{10;25}"),
        (
            "AVERAGEIFS(F1:F4,E1:E4,{1,2},C1:C4,{\"box\";\"Xx\"})",
            "{10,#DIV/0!;#DIV/0!,30}",
        ),
        ("AVERAGEIFS(F1:F4,E1:E4,2)", "25"),
    ]);
}

#[test]
fn maxifs_and_minifs_answer_once_per_criterion() {
    check(&[
        ("MAXIFS(F1:F4,E1:E4,{1,2,9})", "{10,30,0}"),
        ("MINIFS(F1:F4,E1:E4,{1;2;9})", "{10;20;0}"),
        ("MAX(MAXIFS(F1:F4,E1:E4,E1:E2))", "30"),
        (
            "MINIFS(F1:F4,E1:E4,{1,2},F1:F4,{\">10\",\">20\"})",
            "{0,30}",
        ),
        ("MAXIFS(F1:F4,E1:E4,2)", "30"),
    ]);
}

#[test]
fn a_name_of_one_cell_is_one_criterion() {
    let mut model = model();
    model.add_sheet("Q 1").unwrap();
    for (name, formula) in [
        ("One", "Sheet1!$E$2"),
        ("Quoted", "'Q 1'!$A$1"),
        ("Many", "Sheet1!$E$1:$E$2"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model._set("H1", "=COUNTIF(E1:E4,One)");
    model._set("H2", "=SUMIFS(F1:F4,E1:E4,Quoted)");
    model._set("I1", "=COUNTIF(E1:E4,Many)");
    model.evaluate();
    assert_eq!(model._get_text("H1"), "2");
    assert_eq!(model._get_text("H2"), "0");
    assert_eq!(model._get_text("I1"), "1");
    assert_eq!(model._get_text("I2"), "2");
    assert!(model._get_cell("H1").dynamic_range().is_none());
    assert!(model._get_cell("H2").dynamic_range().is_none());
    assert!(model._get_cell("I1").dynamic_range().is_some());
}

#[test]
fn criteria_ranges_of_different_sizes_are_an_error() {
    check(&[
        ("COUNTIFS(E1:E4,1,F1:F3,10)", "#VALUE!"),
        ("SUMIFS(F1:F4,E1:E3,{1,2})", "{#VALUE!,#VALUE!}"),
        ("AVERAGEIFS(F1:F4,E1:E3,1)", "#VALUE!"),
        ("MAXIFS(F1:F4,E1:E3,1)", "#VALUE!"),
        // SUMIF takes any size.
        ("SUMIF(E1:E4,1,F1:F4)", "10"),
    ]);
}

// E1 is evaluated while the first criterion is counted and fills F1, which was read as empty
// just before. The formula is then evaluated again, after E1.
#[test]
fn a_spill_into_an_area_being_counted_is_seen_by_every_criterion() {
    for (first, second) in [("$F$1:$F$1100", "$E$1:$E$1100"), ("Second", "First")] {
        let mut model = new_empty_model();
        model
            .new_defined_name("First", None, "Sheet1!$E$1:$E$1100")
            .unwrap();
        model
            .new_defined_name("Second", None, "Sheet1!$F$1:$F$1100")
            .unwrap();
        model._set(
            "A1",
            &format!("=COUNTIFS({first},{{\"\",2,\">1\"}},{second},1)"),
        );
        model._set(
            "A2",
            &format!("=SUMIFS({second},{first},{{\"\",2,\">1\"}})"),
        );
        model._set("E1", "=SEQUENCE(1,2)");
        model.evaluate();
        let shown = ["A1", "B1", "C1", "A2", "B2", "C2"].map(|cell| model._get_text(cell));
        assert_eq!(shown, ["0", "1", "1", "0", "1", "1"], "{first}");
    }
}
