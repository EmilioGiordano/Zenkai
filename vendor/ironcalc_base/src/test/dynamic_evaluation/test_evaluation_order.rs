#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

//         ║    B    |    C    |   D   |
// ════════╬═════════╪═════════╪═══════╪
//    1    ║ =C1:C3  | =D1:D3  |   5   |
// ────────╫─────────┼─────────┼───────┼
//    2    ║         |         |  10   |
// ────────╫─────────┼─────────┼───────┼
//    3    ║         |         |  15   |
// ────────╫─────────┼─────────┼───────┼
//
// C1=D1:D3 spills to C1=5, C2=10, C3=15.
// B1=C1:C3 spills to B1=5, B2=10, B3=15 (reads C's spill area).
// In natural order B1 is evaluated before C1 and reads zeros.
#[test]
fn spill_reads_other_spill_area() {
    let mut model = new_empty_model();

    model._set("B1", "=C1:C3");
    model._set("C1", "=D1:D3");
    model._set("D1", "5");
    model._set("D2", "10");
    model._set("D3", "15");

    model.evaluate();

    assert_eq!(model._get_text("C1"), "5");
    assert_eq!(model._get_text("C2"), "10");
    assert_eq!(model._get_text("C3"), "15");
    assert_eq!(model._get_text("B1"), "5");
    assert_eq!(model._get_text("B2"), "10");
    assert_eq!(model._get_text("B3"), "15");
}

//         ║    C    |    D    |   E   |   F   |
// ════════╬═════════╪═════════╪═══════╪═══════╪
//    1    ║ =E1:E2  | =F1:F2  |   1   |   3   |
// ────────╫─────────┼─────────┼───────┼───────┼
//    2    ║         |         |   2   |   4   |
// ────────╫─────────┼─────────┼───────┼───────┼
//
// Two independent spill formulas with no cross-dependency.
// Both should evaluate correctly regardless of the initial order.
#[test]
fn independent_spills() {
    let mut model = new_empty_model();

    model._set("C1", "=E1:E2");
    model._set("D1", "=F1:F2");
    model._set("E1", "1");
    model._set("E2", "2");
    model._set("F1", "3");
    model._set("F2", "4");

    model.evaluate();

    assert_eq!(model._get_text("C1"), "1");
    assert_eq!(model._get_text("C2"), "2");
    assert_eq!(model._get_text("D1"), "3");
    assert_eq!(model._get_text("D2"), "4");
}

//         ║    C    |   E   |
// ════════╬═════════╪═══════╪
//    1    ║ =E1:E2  |   1   |
// ────────╫─────────┼───────┼
//    2    ║   99    |   2   |
// ────────╫─────────┼───────┼
//
// A value cell at C2 blocks the spill of C1.
// The ordering algorithm must not suppress the #SPILL! error.
#[test]
fn spill_blocked_by_value() {
    let mut model = new_empty_model();

    model._set("C1", "=E1:E2");
    model._set("C2", "99");
    model._set("E1", "1");
    model._set("E2", "2");

    model.evaluate();

    assert_eq!(model._get_text("C1"), "#SPILL!");
    assert_eq!(model._get_text("C2"), "99");
}

//         ║    A    |    C           |
// ════════╬═════════╪════════════════╪
//    1    ║ =C3*2   | =SEQUENCE(3)   |
// ────────╫─────────┼────────────────┼
//    2    ║         |                |
// ────────╫─────────┼────────────────┼
//    3    ║         |                |
// ────────╫─────────┼────────────────┼
//
// C1=SEQUENCE(3) spills to C1=1, C2=2, C3=3.
// A1=C3*2 reads C3 (a spill cell); after correct evaluation A1=6.
// In natural order A1 is evaluated before C1 and reads 0 from empty C3.
#[test]
fn non_spill_reads_spill_area() {
    let mut model = new_empty_model();

    model._set("A1", "=C3*2");
    model._set("C1", "=SEQUENCE(3)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), "1");
    assert_eq!(model._get_text("C2"), "2");
    assert_eq!(model._get_text("C3"), "3");
    assert_eq!(model._get_text("A1"), "6");
}

// B1 is evaluated before E2, and reads what it spills into F2 only through A1 and H1, which are
// not formulas that spill.
#[test]
fn spill_reads_other_spill_through_formulas() {
    for (reader, value) in [
        ("=TEXTJOIN(\",\",FALSE,F1:F6)", ",2,,,,"),
        ("=CONCAT(F1:F6)", "2"),
        ("=LARGE(F1:F6,1)", "2"),
        ("=SUM(F1:F6)", "2"),
        ("=MATCH(2,F1:F6,0)", "2"),
        ("=VLOOKUP(2,F1:F6,1,FALSE)", "2"),
        ("=F2", "2"),
        ("=SUM(OFFSET(F1,1,0,2,1))", "2"),
        ("=SUM(INDIRECT(\"F1:F6\"))", "2"),
        ("=SUM(late)", "2"),
    ] {
        let mut model = new_empty_model();
        model
            .new_defined_name("late", None, "Sheet1!$F$1:$F$6")
            .unwrap();
        model._set("H1", reader);
        model._set("A1", "=H1");
        model._set("B1", "=A1:A2");
        model._set("E2", "=SEQUENCE(1,2)");
        // The second time E2 spills over what it already covers.
        for _ in 0..2 {
            model.evaluate();
            assert_eq!(model._get_text("F2"), "2", "{reader}");
            assert_eq!(model._get_text("H1"), value, "{reader}");
            assert_eq!(model._get_text("A1"), value, "{reader}");
            assert_eq!(model._get_text("B1"), value, "{reader}");
        }
    }
}

// Each reads the spill of the next one through a formula, so every one has to move.
#[test]
fn a_chain_of_spills_is_ordered_through_formulas() {
    let mut model = new_empty_model();
    model._set("A1", "=SEQUENCE(1,2)*G1");
    model._set("A2", "=SEQUENCE(1,2)*G2");
    model._set("A3", "=SEQUENCE(1,2)*G3");
    model._set("A4", "=SEQUENCE(1,2)");
    model._set("G1", "=SUM(B2:B2)");
    model._set("G2", "=SUM(B3:B3)");
    model._set("G3", "=SUM(B4:B4)");
    model.evaluate();
    assert_eq!(model._get_text("B4"), "2");
    assert_eq!(model._get_text("B3"), "4");
    assert_eq!(model._get_text("B2"), "8");
    assert_eq!(model._get_text("B1"), "16");
}

// Each spills over what the other reads: there is no right order, but it ends.
#[test]
fn spills_that_read_each_other_through_formulas_end() {
    let mut model = new_empty_model();
    model._set("A1", "=SEQUENCE(1,2)+G1*0");
    model._set("A2", "=SEQUENCE(1,2)+G2*0");
    model._set("G1", "=SUM(B2:B2)");
    model._set("G2", "=SUM(B1:B1)");
    model.evaluate();
    let first = model._get_text("B1");
    model.evaluate();
    assert_eq!(model._get_text("B1"), first);
}

// The formula evaluated first reads the spill of A2 in B2 through a range it puts together.
#[test]
fn a_range_put_together_is_read_after_the_spills_in_it() {
    let mut model = new_empty_model();
    model._set("E1", "=SUM(B1:OFFSET(B1,9,0))*SEQUENCE(1)");
    model._set("A2", "=SEQUENCE(1,2)");
    model.evaluate();
    assert_eq!(model._get_text("B2"), "2");
    assert_eq!(model._get_text("E1"), "2");
}

// SUMIF adds as many cells as its criteria range has, so B4 is one of them here.
#[test]
fn a_range_a_criteria_function_resizes_is_read_after_the_spills_in_it() {
    for formula in [
        "=SUMIF(G1:G5,\">0\",B1:B2)*SEQUENCE(1)",
        "=SUM(SUMIF(G1:G5,{\">0\",\">9\"},B1:B2))*SEQUENCE(1)",
    ] {
        let mut model = new_empty_model();
        model._set("G4", "7");
        model._set("E1", formula);
        model._set("A4", "=SEQUENCE(1,2)");
        model.evaluate();
        assert_eq!(model._get_text("B4"), "2");
        assert_eq!(model._get_text("E1"), "2", "{formula}");
    }
}

// Three ways to a name of one cell, B2, that the spill of A2 fills.
#[test]
fn a_name_of_one_cell_is_read_after_the_spill_in_it() {
    for (formula, value) in [
        ("=NPV(1,n)*SEQUENCE(1)", "$1.00"),
        ("=SUMIF(n,\">0\")*SEQUENCE(1)", "2"),
        ("=SUM(SUBTOTAL(9,OFFSET(G1,{0;1},0),n))*SEQUENCE(1)", "4"),
    ] {
        let mut model = new_empty_model();
        model.new_defined_name("n", None, "Sheet1!$B$2").unwrap();
        model._set("E1", formula);
        model._set("A2", "=SEQUENCE(1,2)");
        model.evaluate();
        assert_eq!(model._get_text("B2"), "2");
        assert_eq!(model._get_text("E1"), value, "{formula}");
    }
}
