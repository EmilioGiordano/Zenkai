#![allow(clippy::unwrap_used)]

// What INDEX gives lies inside its first argument, so `A1:INDEX(A:A,n)` is evaluated only after
// an edit inside the range that holds both ends, or one that `n` reads. A value planted in a
// cell is still there after an edit that does not reach it.

use super::test_name_dependencies::{
    assert_as_evaluated_in_full, assert_incremental, plant, set, shown, with_names,
};
use crate::expressions::types::Area;
use crate::UserModel;

const FILLED: (&str, &str) = ("filled", "=Sheet1!$A$1:INDEX(Sheet1!$A:$A,3)");
const LAST: (&str, &str) = ("last", "=Sheet1!$A$3");

// Each with its value while A1 is 1 and once it is 10, `None` when it does not read it.
const BOUNDED: [(&str, &str, Option<&str>); 13] = [
    ("=SUM(A$1:INDEX(A:A,3))", "6", Some("15")),
    ("=SUM(A1:INDEX(A:A,3))", "6", Some("15")),
    ("=SUM(INDEX(A:A,3):A1)", "6", Some("15")),
    ("=SUM(INDEX(A:A,1):INDEX(A:A,3))", "6", Some("15")),
    ("=SUM(INDEX(A2:A4,1):A4)", "9", None),
    ("=SUM(A2:(A3:A4))", "9", None),
    ("=SUM(A$1:INDEX(A2:A4,2,1))", "6", Some("15")),
    ("=SUM(filled)", "6", Some("15")),
    ("=COUNTIF(A$1:INDEX(A:A,3),\">1\")", "2", Some("3")),
    ("=SUMPRODUCT((A$1:INDEX(A:A,3)=A1)*1)", "1", Some("1")),
    ("=SUBTOTAL(109,A$1:INDEX(A:A,3))", "6", Some("15")),
    ("=SUM(B$1:INDEX(B:B,A1+1))", "20", Some("110")),
    ("=SUM(B$1:INDEX(B:B,2))", "20", None),
];

#[test]
fn only_an_edit_inside_what_a_range_to_index_can_read_evaluates_it() {
    let mut model = with_names(&[FILLED]);
    for (row, (formula, before, _)) in (1..).zip(BOUNDED) {
        set(&mut model, row, 3, formula);
        assert_eq!(shown(&model, row, 3), before, "{formula}");
    }
    for row in (1..).take(BOUNDED.len()) {
        plant(&mut model, row, 3);
    }
    set(&mut model, 30, 9, "7");
    assert_incremental(&model);
    for (row, (formula, _, _)) in (1..).zip(BOUNDED) {
        assert_eq!(shown(&model, row, 3), "99", "{formula}");
    }
    set(&mut model, 1, 1, "10");
    assert_incremental(&model);
    for (row, (formula, _, after)) in (1..).zip(BOUNDED) {
        assert_eq!(shown(&model, row, 3), after.unwrap_or("99"), "{formula}");
    }
}

#[test]
fn a_range_whose_ends_cannot_be_bounded_is_evaluated_after_every_edit() {
    for formula in [
        "=SUM(A1:OFFSET(A1,2,0))",
        "=SUM(A1:INDIRECT(\"A3\"))",
        "=SUM(A1:last)",
        "=SUM(A1:INDEX(filled,3))",
        "=SUM(A1:INDEX(INDIRECT(\"A1:A4\"),3))",
        "=SUM(A1:INDEX(OFFSET(A1,0,0,4,1),3))",
        "=SUM(A1:INDEX(IF(B1>0,A1:A4,B1:B4),3))",
        "=SUM(LET(n,3,SUM(A1:INDEX(A:A,n))))",
        "=COUNTIF(filled,\">1\")",
        "=SUMIF(A1:INDEX(A:A,3),\">1\",B1:B3)",
        "=SUMIF(A1:A3,\">1\",B1:INDEX(B:B,3))",
    ] {
        let mut model = with_names(&[FILLED, LAST]);
        set(&mut model, 1, 3, formula);
        let value = shown(&model, 1, 3);
        assert!(value.parse::<f64>().is_ok(), "{formula} gives {value}");
        plant(&mut model, 1, 3);
        set(&mut model, 30, 9, "7");
        assert_eq!(shown(&model, 1, 3), value, "{formula}");
    }
}

// Column C from the first row.
fn fill(model: &mut UserModel, formula: &str, last: i32) {
    set(model, 1, 3, formula);
    let source = Area {
        sheet: 0,
        row: 1,
        column: 3,
        width: 1,
        height: 1,
    };
    model.auto_fill_rows(&source, last).unwrap();
}

#[test]
fn a_range_to_index_filled_down_a_column_is_followed_from_each_cell() {
    let mut model = with_names(&[]);
    fill(&mut model, "=SUM(A$1:INDEX(A:A,ROW()))", 20);
    assert_eq!(shown(&model, 20, 3), "10");
    plant(&mut model, 9, 3);
    set(&mut model, 30, 9, "7");
    assert_incremental(&model);
    assert_eq!(shown(&model, 9, 3), "99");
    set(&mut model, 3, 1, "5");
    assert_incremental(&model);
    for (row, total) in [(1, "1"), (2, "3"), (3, "8"), (9, "12"), (20, "12")] {
        assert_eq!(shown(&model, row, 3), total, "row {row}");
    }
    model.insert_rows(0, 2, 1).unwrap();
    assert_eq!(model.get_model().missing_dependencies(), Some(Vec::new()));
    assert_as_evaluated_in_full(&model, "a row inserted");
    set(&mut model, 2, 1, "100");
    assert_incremental(&model);
    assert_as_evaluated_in_full(&model, "the new row filled");
    model.delete_rows(0, 1, 1).unwrap();
    assert_eq!(model.get_model().missing_dependencies(), Some(Vec::new()));
    assert_as_evaluated_in_full(&model, "the first row deleted");
    for step in ["the first row back", "the new row empty", "no new row"] {
        model.undo().unwrap();
        assert_as_evaluated_in_full(&model, step);
    }
    set(&mut model, 3, 1, "3");
    assert_eq!(shown(&model, 20, 3), "10");
}

// One end moves with the cell and the other does not, so the range that holds both is another
// for the cells past row 30.
#[test]
fn ends_that_part_down_a_column_are_followed_from_each_cell() {
    let mut model = with_names(&[]);
    fill(&mut model, "=SUM(B1:INDEX(B$1:B$30,30))", 40);
    assert_eq!(shown(&model, 1, 3), "300");
    assert_eq!(shown(&model, 40, 3), "110");
    set(&mut model, 38, 2, "20");
    assert_incremental(&model);
    for (row, total) in [(1, "300"), (37, "80"), (38, "100"), (40, "120")] {
        assert_eq!(shown(&model, row, 3), total, "row {row}");
    }
    assert_as_evaluated_in_full(&model, "an edit below the fixed end");
}

#[test]
fn a_range_that_could_hold_its_own_cell_is_no_circle_until_it_does() {
    let mut model = with_names(&[]);
    set(&mut model, 1, 2, "5");
    set(&mut model, 6, 1, "=SUM(A$1:INDEX(A:A,B$1))");
    set(&mut model, 8, 1, "=A6+1");
    assert_eq!(shown(&model, 8, 1), "11");
    set(&mut model, 1, 1, "10");
    assert_incremental(&model);
    assert_eq!(shown(&model, 6, 1), "19");
    assert_eq!(shown(&model, 8, 1), "20");
    for (last, own) in [("6", "#CIRC!"), ("8", "#CIRC!"), ("4", "19")] {
        set(&mut model, 1, 2, last);
        assert_eq!(shown(&model, 6, 1), own, "up to row {last}");
        assert_as_evaluated_in_full(&model, last);
    }
    set(&mut model, 7, 1, "3");
    assert_incremental(&model);
    assert_eq!(shown(&model, 6, 1), "19");
}

// Before, one such formula made every edit of a workbook with a circle evaluate it whole.
#[test]
fn an_edit_away_from_a_circle_evaluates_only_what_it_reaches() {
    let mut model = with_names(&[]);
    set(&mut model, 1, 5, "=F1+1");
    set(&mut model, 1, 6, "=E1+1");
    set(&mut model, 1, 3, "=SUM(A$1:INDEX(A:A,3))");
    set(&mut model, 30, 9, "7");
    assert_incremental(&model);
    set(&mut model, 1, 1, "10");
    assert_incremental(&model);
    assert_eq!(shown(&model, 1, 3), "15");
    set(&mut model, 2, 1, "=E1");
    assert_as_evaluated_in_full(&model, "the range reads the circle");
}

#[test]
fn hiding_a_row_of_the_range_changes_a_subtotal_to_index() {
    let mut model = with_names(&[]);
    set(&mut model, 1, 3, "=SUBTOTAL(109,A$1:INDEX(A:A,3))");
    set(&mut model, 2, 3, "=SUM(A$1:INDEX(A:A,3))");
    plant(&mut model, 2, 3);
    model.set_rows_hidden(0, 3, 3, true).unwrap();
    assert_incremental(&model);
    assert_eq!(shown(&model, 1, 3), "3");
    assert_eq!(shown(&model, 2, 3), "99");
}

#[test]
fn a_rule_over_a_range_whose_ends_part_reads_what_each_cell_does() {
    use crate::cf_types::CfRuleInput;
    use crate::types::{Color, Dxf, Fill};

    let mut model = with_names(&[]);
    let rule = CfRuleInput::Formula {
        formula: "=SUM($B1:INDEX($B$1:$B$30,30))>100".to_string(),
        format: Dxf {
            fill: Some(Fill {
                color: Color::Rgb("#FF0000".to_string()),
            }),
            ..Dxf::default()
        },
        stop_if_true: false,
    };
    model.add_conditional_formatting(0, "E1:E40", rule).unwrap();
    set(&mut model, 38, 2, "50");
    let styles = |model: &UserModel| -> Vec<String> {
        (1..=40)
            .map(|row| {
                let style = model.get_model().get_extended_style_for_cell(0, row, 5);
                format!("{:?}", style.unwrap())
            })
            .collect()
    };
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    assert_eq!(styles(&model), styles(&fresh));
}
