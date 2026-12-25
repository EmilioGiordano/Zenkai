#![allow(clippy::unwrap_used)]

// Only the cells an edit reaches through a name are evaluated. A value planted in a cell is
// still there after an edit that does not reach it, and gone once the cell is evaluated.

use crate::constants::LAST_ROW;
use crate::expressions::types::Area;
use crate::types::FormulaValue;
use crate::{Recalculation, UserModel};

pub(super) fn set(model: &mut UserModel, row: i32, column: i32, input: &str) {
    model.set_user_input(0, row, column, input).unwrap();
}

pub(super) fn shown(model: &UserModel, row: i32, column: i32) -> String {
    model.get_formatted_cell_value(0, row, column).unwrap()
}

pub(super) fn plant(model: &mut UserModel, row: i32, column: i32) {
    let cells = &mut model.model.workbook.worksheets[0].sheet_data;
    let cell = cells.get_mut(row, column).unwrap();
    *cell.formula_value_mut().unwrap() = FormulaValue::Number(99.0);
}

#[track_caller]
pub(super) fn assert_incremental(model: &UserModel) {
    let model = model.get_model();
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model.missing_dependencies(), Some(Vec::new()));
}

pub(super) fn assert_as_evaluated_in_full(model: &UserModel, context: &str) {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    let sheets = model.get_model().workbook.worksheets.iter();
    for (kept, full) in sheets.zip(&fresh.get_model().workbook.worksheets) {
        assert!(kept.sheet_data == full.sheet_data, "{context}");
    }
}

// A1:A4 hold 1 to 4 and B1:B40 hold 10.
pub(super) fn with_names(names: &[(&str, &str)]) -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for row in 1..=4 {
        set(&mut model, row, 1, &row.to_string());
    }
    for row in 1..=40 {
        set(&mut model, row, 2, "10");
    }
    for (name, formula) in names {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    model
}

const RATE: (&str, &str) = ("rate", "=0.5");
const TOT: (&str, &str) = ("Tot", "=SUM(Sheet1!$A$1:$A$3)*rate");

#[test]
fn an_edit_evaluates_only_the_cells_whose_names_read_it() {
    let mut model = with_names(&[
        RATE,
        TOT,
        ("outer", "=Tot+1"),
        ("cell", "=Sheet1!$A$1"),
        ("area", "=Sheet1!$A$1:$A$4"),
    ]);
    let formulas = [
        ("=B1*rate", "5", None),
        ("=B2*Tot", "30", Some("75")),
        ("=Tot", "3", Some("7.5")),
        ("=outer*2", "8", Some("17")),
        ("=cell+1", "2", Some("11")),
        ("=SUM(area)", "10", Some("19")),
        ("=COUNTIF(B1:B9,B1*rate*2)", "9", None),
    ];
    for (row, (formula, before, _)) in (1..).zip(formulas) {
        set(&mut model, row, 3, formula);
        assert_eq!(shown(&model, row, 3), before, "{formula}");
        plant(&mut model, row, 3);
    }
    set(&mut model, 30, 9, "7");
    assert_incremental(&model);
    for (row, (formula, _, _)) in (1..).zip(formulas) {
        assert_eq!(shown(&model, row, 3), "99", "{formula}");
    }
    set(&mut model, 1, 1, "10");
    assert_incremental(&model);
    for (row, (formula, _, after)) in (1..).zip(formulas) {
        assert_eq!(shown(&model, row, 3), after.unwrap_or("99"), "{formula}");
    }
}

pub(super) fn fill(model: &mut UserModel, formula: &str, first: i32, last: i32) {
    set(model, first, 3, formula);
    let below = Area {
        sheet: 0,
        row: first + 1,
        column: 3,
        width: 1,
        height: last - first,
    };
    assert!(model.fill_formula((first, 3), &below).unwrap());
}

pub(super) fn runs(model: &UserModel) -> usize {
    let dependencies = model.get_model().dependencies.as_ref().unwrap();
    dependencies.index.run_areas().len()
}

// Typed, the first is stored as a dynamic array, as `Tot` could give several values.
#[test]
fn a_name_in_a_filled_formula_is_followed_for_all_its_cells() {
    for formula in ["=B1*Tot*rate", "=B1*SUM(Tot)*rate"] {
        let mut model = with_names(&[RATE, TOT]);
        fill(&mut model, formula, 1, 20);
        assert_eq!(runs(&model), 1, "{formula}");
        assert_eq!(shown(&model, 20, 3), "15");
        plant(&mut model, 9, 3);
        set(&mut model, 30, 9, "7");
        assert_incremental(&model);
        assert_eq!(shown(&model, 9, 3), "99");
        set(&mut model, 1, 1, "3");
        assert_incremental(&model);
        for row in [1, 2, 9, 20] {
            assert_eq!(shown(&model, row, 3), "20", "{formula}, row {row}");
        }
        model.insert_rows(0, 2, 1).unwrap();
        assert_eq!(model.get_model().missing_dependencies(), Some(Vec::new()));
        set(&mut model, 1, 1, "1");
        for row in [1, 3, 10, 21] {
            assert_eq!(shown(&model, row, 3), "15", "{formula}, row {row}");
        }
        model.undo().unwrap();
        model.undo().unwrap();
        assert_eq!(shown(&model, 20, 3), "20");
        set(&mut model, 3, 1, "4");
        assert_eq!(shown(&model, 20, 3), "22.5");
    }
}

// From column C, the cell two columns before and a row above, or a row below.
const ABOVE: (&str, &str) = ("near", "=Sheet1!XFC1048576*2");
const BELOW: (&str, &str) = ("near", "=Sheet1!XFC2*2");

#[test]
fn a_relative_name_is_followed_from_each_cell() {
    let mut model = with_names(&[ABOVE]);
    fill(&mut model, "=near+0", 2, 12);
    assert_eq!(runs(&model), 1);
    assert_eq!(shown(&model, 2, 3), "2");
    plant(&mut model, 3, 3);
    plant(&mut model, 5, 3);
    set(&mut model, 4, 1, "50");
    assert_incremental(&model);
    assert_eq!(shown(&model, 5, 3), "100");
    assert_eq!(shown(&model, 3, 3), "99");
}

// The name goes on from the other end of the sheet, so its cells do not move in step.
#[test]
fn a_fill_whose_name_goes_past_the_sheet_keeps_each_cell_apart() {
    for (name, source, first, wraps, read) in [
        (ABOVE, 13, 1, 1, LAST_ROW),
        (BELOW, LAST_ROW - 12, LAST_ROW - 11, LAST_ROW, 1),
    ] {
        let mut model = with_names(&[name]);
        set(&mut model, source, 3, "=near+0");
        let target = Area {
            sheet: 0,
            row: first,
            column: 3,
            width: 1,
            height: 12,
        };
        assert!(model.fill_formula((source, 3), &target).unwrap());
        assert_eq!(runs(&model), 0);
        set(&mut model, read, 1, "7");
        assert_incremental(&model);
        assert_eq!(shown(&model, wraps, 3), "14");
        set(&mut model, first + 5, 1, "8");
        assert_incremental(&model);
        let reader = if first == 1 { first + 6 } else { first + 4 };
        assert_eq!(shown(&model, reader, 3), "16");
    }
}

#[test]
fn a_name_that_does_not_tell_what_it_reads_is_always_evaluated() {
    let long = format!("=Sheet1!XFC1{}", "+0".repeat(80));
    let mut model = with_names(&[
        ("clock", "=NOW()*0+1"),
        ("moved", "=OFFSET(Sheet1!$A$1,1,0)"),
        ("told", "=INDIRECT(\"Sheet1!A2\")"),
        ("long", &long),
        ("twice", "=LAMBDA(x,x*2)"),
    ]);
    let formulas = [
        ("=SUM(clock)", "1"),
        ("=SUM(moved)", "2"),
        ("=SUM(told)", "2"),
        ("=SUM(long)", "4"),
        ("=SUM(twice(A4))", "8"),
    ];
    for (row, (formula, _)) in (1..).zip(formulas) {
        set(&mut model, row, 3, formula);
    }
    for row in 1..=5 {
        plant(&mut model, row, 3);
    }
    set(&mut model, 30, 9, "7");
    assert_incremental(&model);
    for (row, (formula, value)) in (1..).zip(formulas) {
        assert_eq!(shown(&model, row, 3), value, "{formula}");
    }
}

#[test]
fn inserting_rows_does_not_evaluate_the_cells_of_a_constant_name() {
    let mut model = with_names(&[RATE, TOT]);
    set(&mut model, 5, 3, "=B5*rate");
    set(&mut model, 6, 3, "=B6*SUM(Tot)");
    plant(&mut model, 5, 3);
    model.insert_rows(0, 2, 1).unwrap();
    assert_incremental(&model);
    assert_eq!(shown(&model, 6, 3), "99");
    assert_eq!(shown(&model, 7, 3), "30");
    set(&mut model, 2, 1, "4");
    assert_eq!(shown(&model, 7, 3), "50");
    set(&mut model, 6, 2, "20");
    assert_eq!(shown(&model, 6, 3), "10");
}

#[test]
fn a_name_that_lost_its_cells_follows_them_again_once_undone() {
    for formula in ["=Sheet1!$A$2", "=Sheet1!$A$2*3", "=SUM(Sheet1!$A$2)"] {
        let mut model = with_names(&[("lost", formula)]);
        set(&mut model, 9, 3, "=SUM(lost)+1");
        let before = shown(&model, 9, 3);
        model.delete_rows(0, 2, 1).unwrap();
        assert_eq!(shown(&model, 8, 3), "#REF!", "{formula}");
        // Indexed from scratch while the name reads nothing.
        model.new_defined_name("other", None, "=1").unwrap();
        model.delete_defined_name("other", None).unwrap();
        for _ in 0..3 {
            model.undo().unwrap();
        }
        assert_eq!(shown(&model, 9, 3), before, "{formula}");
        set(&mut model, 2, 1, "20");
        let after = if formula.ends_with("*3") { "61" } else { "21" };
        assert_eq!(shown(&model, 9, 3), after, "{formula}");
    }
}

#[test]
fn a_name_defined_again_renamed_or_deleted_is_followed_as_it_is_then() {
    let mut model = with_names(&[RATE, TOT]);
    set(&mut model, 1, 3, "=B1*Tot");
    model
        .update_defined_name("Tot", None, "Tot", None, "=Sheet1!$B$30")
        .unwrap();
    set(&mut model, 30, 2, "4");
    assert_incremental(&model);
    assert_eq!(shown(&model, 1, 3), "40");
    // Before `rate` in order, where `Tot` was after it.
    model
        .update_defined_name("Tot", None, "a_total", None, "=Sheet1!$B$30")
        .unwrap();
    set(&mut model, 30, 2, "5");
    assert_incremental(&model);
    assert_eq!(shown(&model, 1, 3), "50");
    model.delete_defined_name("a_total", None).unwrap();
    assert_eq!(shown(&model, 1, 3), "#NAME?");
    model.undo().unwrap();
    set(&mut model, 30, 2, "6");
    assert_incremental(&model);
    assert_eq!(shown(&model, 1, 3), "60");
}

#[test]
fn the_edit_after_undoing_or_redoing_one_of_a_name_is_incremental() {
    type NameEdit = fn(&mut UserModel) -> Result<(), String>;
    let edits: [(NameEdit, &str); 3] = [
        (
            |model| model.new_defined_name("other", None, "=Sheet1!$A$1"),
            "50",
        ),
        (
            |model| model.update_defined_name("cell", None, "cell", None, "=Sheet1!$B$30*2"),
            "100",
        ),
        (|model| model.delete_defined_name("cell", None), "#NAME?"),
    ];
    for (edit, redone) in edits {
        let mut model = with_names(&[RATE, ("cell", "=Sheet1!$B$30")]);
        set(&mut model, 1, 3, "=B1*cell");
        edit(&mut model).unwrap();
        model.undo().unwrap();
        set(&mut model, 30, 2, "4");
        assert_incremental(&model);
        assert_eq!(shown(&model, 1, 3), "40");
        edit(&mut model).unwrap();
        model.undo().unwrap();
        model.redo().unwrap();
        set(&mut model, 30, 2, "5");
        assert_incremental(&model);
        assert_eq!(shown(&model, 1, 3), redone);
    }
}

#[test]
fn a_name_of_a_sheet_that_hides_one_of_the_workbook_is_the_one_followed() {
    type Edit = fn(&mut UserModel);
    let mut model = with_names(&[("cell", "=Sheet1!$B$30")]);
    model.new_sheet().unwrap();
    set(&mut model, 1, 3, "=cell*2");
    model.set_user_input(1, 1, 1, "=cell*2").unwrap();
    // What the workbook's name and the sheet's give to a cell of each sheet.
    let steps: [(&str, Edit, [&str; 2]); 6] = [
        (
            "only the workbook has it",
            |model| set(model, 30, 2, "1"),
            ["2", "2"],
        ),
        (
            "the sheet has one too",
            |model| {
                model
                    .new_defined_name("CELL", Some(1), "=Sheet1!$B$31+0")
                    .unwrap();
                set(model, 31, 2, "3");
            },
            ["2", "6"],
        ),
        (
            "the hidden one changes",
            |model| set(model, 30, 2, "4"),
            ["8", "6"],
        ),
        (
            "the one that hides it changes",
            |model| set(model, 31, 2, "5"),
            ["8", "10"],
        ),
        (
            "it is gone",
            |model| {
                model.delete_defined_name("cell", Some(1)).unwrap();
                set(model, 30, 2, "6");
            },
            ["12", "12"],
        ),
        (
            "it is back",
            |model| {
                model.undo().unwrap();
                model.undo().unwrap();
                set(model, 31, 2, "7");
            },
            ["8", "14"],
        ),
    ];
    for (context, edit, values) in steps {
        edit(&mut model);
        assert_incremental(&model);
        let of_other = model.get_formatted_cell_value(1, 1, 1).unwrap();
        assert_eq!([shown(&model, 1, 3), of_other], values, "{context}");
        assert_as_evaluated_in_full(&model, context);
    }
}

#[test]
fn hiding_and_showing_rows_is_followed_through_a_name_with_subtotal() {
    type Edit = fn(&mut UserModel);
    let mut model = with_names(&[
        ("visible", "=SUBTOTAL(109,Sheet1!$A$1:$A$4)"),
        ("beside", "=SUBTOTAL(109,Sheet1!XFC1:XFC4)"),
        ("area", "=Sheet1!$A$1:$A$4"),
    ]);
    set(&mut model, 1, 3, "=beside");
    set(&mut model, 9, 3, "=visible*2");
    set(&mut model, 10, 3, "=SUBTOTAL(109,area)");
    let steps: [(&str, Edit, [&str; 3]); 6] = [
        (
            "hidden",
            |model| model.set_rows_hidden(0, 2, 3, true).unwrap(),
            ["5", "10", "5"],
        ),
        (
            "edited in a hidden row",
            |model| set(model, 2, 1, "20"),
            ["5", "10", "5"],
        ),
        (
            "edited in a row shown",
            |model| set(model, 1, 1, "2"),
            ["6", "12", "6"],
        ),
        (
            "shown",
            |model| model.set_rows_hidden(0, 2, 3, false).unwrap(),
            ["29", "58", "29"],
        ),
        (
            "hidden again by undo",
            |model| model.undo().unwrap(),
            ["6", "12", "6"],
        ),
        (
            "shown again by redo",
            |model| model.redo().unwrap(),
            ["29", "58", "29"],
        ),
    ];
    for (context, edit, values) in steps {
        edit(&mut model);
        assert_incremental(&model);
        let read = [1, 9, 10].map(|row| shown(&model, row, 3));
        assert_eq!(read, values, "{context}");
        assert_as_evaluated_in_full(&model, context);
    }
}

#[test]
fn a_name_that_calls_a_lambda_that_calls_itself_is_followed() {
    let mut model = with_names(&[
        RATE,
        ("weight", "=Sheet1!$B$30"),
        ("weighted", "=LAMBDA(n,IF(n=0,0,n*weight+weighted(n-1)))"),
        ("total", "=SUM(weighted(Sheet1!$A$4))"),
    ]);
    model.model.lambda_use.limits.depth = 150;
    set(&mut model, 1, 3, "=total");
    set(&mut model, 2, 3, "=SUM(weighted(A3))");
    set(&mut model, 3, 3, "=B1*rate");
    fill(&mut model, "=total+B5", 5, 8);
    let read = |model: &UserModel| [1, 2, 5, 8].map(|row| shown(model, row, 3));
    assert_eq!(read(&model), ["100", "60", "110", "110"]);
    for (row, column, input, values) in [
        (30, 2, "2", ["20", "12", "30", "30"]),
        (4, 1, "5", ["30", "12", "40", "40"]),
        (8, 2, "1", ["30", "12", "40", "31"]),
    ] {
        set(&mut model, row, column, input);
        assert_incremental(&model);
        assert_eq!(read(&model), values);
        assert_as_evaluated_in_full(&model, input);
    }
    plant(&mut model, 3, 3);
    set(&mut model, 4, 1, "-1");
    assert_incremental(&model);
    assert_eq!(read(&model), ["#NUM!", "12", "#NUM!", "#NUM!"]);
    model.undo().unwrap();
    assert_incremental(&model);
    assert_eq!(read(&model), ["30", "12", "40", "31"]);
    assert_eq!(shown(&model, 3, 3), "99");
}

// SUMIF adds as many cells as the range of its condition has, past the end of the name.
#[test]
fn a_name_read_past_its_end_is_followed() {
    let mut model = with_names(&[("short", "=Sheet1!$A$1:$A$2")]);
    set(&mut model, 1, 5, "=SUMIF(B1:B4,10,short)");
    assert_eq!(shown(&model, 1, 5), "10");
    set(&mut model, 4, 1, "14");
    assert_eq!(shown(&model, 1, 5), "20");
}
