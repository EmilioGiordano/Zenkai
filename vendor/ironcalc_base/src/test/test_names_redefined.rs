#![allow(clippy::unwrap_used)]

use crate::UserModel;

const FORMULAS: [&str; 5] = ["=n", "=n*2", "=ABS(n)", "=SUM(n*2)", "=n+B9"];

// The formulas go in row 5, outside of A1:A3, and in row 2.
fn model_with_a_name_of_one_cell() -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for (row, value) in [(1, "1"), (2, "2"), (3, "4")] {
        model.set_user_input(0, row, 1, value).unwrap();
    }
    model.new_defined_name("n", None, "Sheet1!$A$1").unwrap();
    for (column, formula) in (3..).zip(FORMULAS) {
        model.set_user_input(0, 5, column, formula).unwrap();
        model.set_user_input(0, 2, column, formula).unwrap();
    }
    model
}

fn assert_shown(model: &UserModel, row: i32, values: [&str; 5]) {
    for ((column, formula), value) in (3..).zip(FORMULAS).zip(values) {
        let shown = model.get_formatted_cell_value(0, row, column).unwrap();
        assert_eq!(shown, value, "{formula} in row {row}");
        assert_eq!(model.get_cell_content(0, row, column).unwrap(), formula);
        let worksheet = model.get_model().workbook.worksheet(0).unwrap();
        let size = worksheet.cell(row, column).unwrap().dynamic_range();
        assert_eq!(size, None, "{formula} in row {row}");
    }
}

fn assert_one_cell(model: &UserModel) {
    for row in [2, 5] {
        assert_shown(model, row, ["1", "2", "1", "2", "1"]);
    }
}

fn assert_cut(model: &UserModel) {
    assert_shown(model, 5, ["#VALUE!"; 5]);
    assert_shown(model, 2, ["2", "4", "2", "4", "2"]);
}

fn redefine(model: &mut UserModel, formula: &str) {
    model
        .update_defined_name("n", None, "n", None, formula)
        .unwrap();
}

// As in Excel: the formulas stay plain and take the cell of their row.
#[test]
fn plain_formulas_cut_a_name_redefined_as_a_range() {
    let mut model = model_with_a_name_of_one_cell();
    assert_one_cell(&model);
    redefine(&mut model, "Sheet1!$A$1:$A$3");
    assert_cut(&model);
    model.evaluate();
    assert_cut(&model);
    model.undo().unwrap();
    assert_one_cell(&model);
    model.redo().unwrap();
    assert_cut(&model);
    let mut reopened = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    reopened.evaluate();
    assert_cut(&reopened);
}

#[test]
fn plain_formulas_cut_a_name_redefined_as_a_formula_that_gives_a_range() {
    let mut model = model_with_a_name_of_one_cell();
    redefine(&mut model, "=OFFSET(Sheet1!$A$1,0,0,3,1)");
    assert_cut(&model);
    model.undo().unwrap();
    assert_one_cell(&model);
    model.redo().unwrap();
    assert_cut(&model);
}

#[test]
fn an_edit_updates_the_formulas_that_cut_a_redefined_name() {
    let mut model = model_with_a_name_of_one_cell();
    redefine(&mut model, "Sheet1!$A$1:$A$3");
    model.set_user_input(0, 2, 1, "5").unwrap();
    assert_shown(&model, 2, ["5", "10", "5", "10", "5"]);
    model.set_user_input(0, 1, 1, "7").unwrap();
    assert_shown(&model, 2, ["5", "10", "5", "10", "5"]);
    assert_shown(&model, 5, ["#VALUE!"; 5]);
}

// The same text in two cells: the one typed after the change reads the whole range.
#[test]
fn a_formula_typed_after_the_change_reads_the_whole_range() {
    let mut model = model_with_a_name_of_one_cell();
    redefine(&mut model, "Sheet1!$A$1:$A$3");
    model.set_user_input(0, 5, 9, "=SUM(n*2)").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 5, 9).unwrap(), "14");
    assert_cut(&model);
}

#[test]
fn a_filled_formula_cuts_the_name_too() {
    let mut model = model_with_a_name_of_one_cell();
    redefine(&mut model, "Sheet1!$A$1:$A$3");
    let target = crate::expressions::types::Area {
        sheet: 0,
        row: 3,
        column: 4,
        width: 1,
        height: 2,
    };
    assert!(model.fill_formula((2, 4), &target).unwrap());
    assert_eq!(model.get_formatted_cell_value(0, 3, 4).unwrap(), "8");
    assert_eq!(model.get_formatted_cell_value(0, 4, 4).unwrap(), "#VALUE!");
}

#[test]
fn a_name_of_a_sheet_that_hides_one_of_the_workbook_is_cut_too() {
    let mut model = model_with_a_name_of_one_cell();
    model
        .new_defined_name("n", Some(0), "Sheet1!$A$1:$A$3")
        .unwrap();
    assert_cut(&model);
    model.undo().unwrap();
    assert_one_cell(&model);
}

#[test]
fn a_criterion_built_on_a_redefined_name_takes_the_cell_of_its_row() {
    let mut model = model_with_a_name_of_one_cell();
    model
        .set_user_input(0, 2, 9, "=COUNTIFS(A1:A3,\">=\"&n)")
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 2, 9).unwrap(), "3");
    redefine(&mut model, "Sheet1!$A$1:$A$3");
    assert_eq!(model.get_formatted_cell_value(0, 2, 9).unwrap(), "2");
}

#[test]
fn the_functions_that_answer_once_per_element_cut_a_redefined_name() {
    let mut model = model_with_a_name_of_one_cell();
    for (column, formula) in [(9, "=ABS(n)"), (10, "=MOD(n,4)"), (11, "=ROUND(n+0.4,0)")] {
        model.set_user_input(0, 2, column, formula).unwrap();
        model.set_user_input(0, 5, column, formula).unwrap();
    }
    redefine(&mut model, "Sheet1!$A$1:$A$3");
    let shown = |row, column| model.get_formatted_cell_value(0, row, column).unwrap();
    assert_eq!([shown(2, 9), shown(2, 10), shown(2, 11)], ["2"; 3]);
    assert_eq!([shown(5, 9), shown(5, 10), shown(5, 11)], ["#VALUE!"; 3]);
}
