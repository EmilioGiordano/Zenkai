#![allow(clippy::unwrap_used)]

use super::test_cached_arrays::cells;
use crate::types::{ArrayKind, Cell, FormulaValue, SpillValue};
use crate::{Model, UserModel};

// Macro calls a function that is not known, and Reader reads Macro: a file that uses them keeps
// the values it stores until a name gives something else. A4 calls the function itself.
fn seeded() -> Model<'static> {
    let mut seed = Model::new_empty("released", "en", "UTC", "en").unwrap();
    seed.new_defined_name("Macro", None, "=MYMACRO(1)").unwrap();
    seed.new_defined_name("Reader", None, "=Macro+1").unwrap();
    for (row, formula) in [
        (1, "=Macro"),
        (2, "=Reader"),
        (3, "=A2*2"),
        (4, "=MYMACRO(2)"),
    ] {
        seed.set_user_input(0, row, 1, formula.to_string()).unwrap();
    }
    seed
}

// As a file gives the book of `seed`, with 999 stored in A1, A2 and A4.
fn opened(seed: Model) -> UserModel<'static> {
    let mut book = seed.workbook;
    for row in [1, 2, 4] {
        let cell = book.worksheets[0].sheet_data.get_mut(row, 1).unwrap();
        *cell.formula_value_mut().unwrap() = FormulaValue::Number(999.0);
    }
    let mut model = Model::from_workbook(book, "en").unwrap();
    model.evaluate();
    UserModel::from_model(model)
}

fn column_a(model: &UserModel) -> [String; 4] {
    [1, 2, 3, 4].map(|row| model.get_formatted_cell_value(0, row, 1).unwrap())
}

fn assert_as_evaluated_whole(model: &UserModel) {
    let mut whole = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    whole.evaluate();
    assert_eq!(cells(model), cells(&whole));
}

// `edit` leaves `expected` in column A; undo gives back every cell as it was, and redo the edit.
#[track_caller]
fn assert_released(edit: impl Fn(&mut UserModel) -> Result<(), String>, expected: [&str; 4]) {
    let mut model = opened(seeded());
    assert_eq!(column_a(&model), ["999", "999", "1998", "999"]);
    let before = cells(&model);
    edit(&mut model).unwrap();
    for _ in 0..2 {
        assert_eq!(column_a(&model), expected);
        assert_as_evaluated_whole(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        let bytes = model.to_bytes_with_history().unwrap();
        model = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
        model.redo().unwrap();
    }
}

#[test]
fn a_name_that_gives_something_else_replaces_the_values_the_file_stored() {
    assert_released(
        |model| model.update_defined_name("Macro", None, "Macro", None, "=5"),
        ["5", "6", "12", "999"],
    );
}

#[test]
fn a_name_read_through_another_one_alone_replaces_the_values_that_read_it() {
    assert_released(
        |model| model.update_defined_name("Reader", None, "Reader", None, "=7"),
        ["999", "7", "14", "999"],
    );
}

#[test]
fn a_name_of_the_sheet_replaces_the_value_of_the_one_it_hides() {
    let mut model = opened(seeded());
    let before = cells(&model);
    model.new_defined_name("Macro", Some(0), "=3").unwrap();
    assert_eq!(column_a(&model)[0], "3");
    assert_eq!(column_a(&model)[3], "999");
    assert_as_evaluated_whole(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
}

#[test]
fn a_deleted_name_leaves_no_value_of_the_file() {
    assert_released(
        |model| model.delete_defined_name("Macro", None),
        ["#NAME?", "#NAME?", "#NAME?", "999"],
    );
}

#[test]
fn a_name_that_still_calls_the_function_keeps_the_values_of_the_file() {
    let mut model = opened(seeded());
    let before = cells(&model);
    model
        .update_defined_name("Macro", None, "Macro", None, "=MYMACRO(3)")
        .unwrap();
    assert_eq!(cells(&model), before);
    model
        .update_defined_name("Macro", None, "Other", None, "=MYMACRO(3)")
        .unwrap();
    assert_eq!(column_a(&model), ["999", "999", "1998", "999"]);
}

// Two by two at C1, with every cell stored, and the sum of what it and a larger one cover.
#[test]
fn an_array_the_file_stored_spills_what_its_name_gives_and_comes_back_whole() {
    let mut seed = seeded();
    seed.new_defined_name("Block", None, "=MYMACRO(4)").unwrap();
    seed.set_user_input(0, 1, 3, "=Block".to_string()).unwrap();
    seed.set_user_input(0, 1, 7, "=SUM(C1:F9)".to_string())
        .unwrap();
    let data = &mut seed.workbook.worksheets[0].sheet_data;
    let formula = data.get(1, 3).unwrap().get_formula().unwrap();
    data.insert(
        1,
        3,
        Cell::new_array_formula(
            formula,
            0,
            (2, 2),
            ArrayKind::Dynamic,
            FormulaValue::Number(10.0),
        ),
    );
    for (row, column, value) in [(1, 4, 20.0), (2, 3, 30.0), (2, 4, 40.0)] {
        data.insert(
            row,
            column,
            Cell::new_spill_cell(0, (1, 3), SpillValue::Number(value)),
        );
    }
    let mut model = opened(seed);
    let sum = |model: &UserModel| model.get_formatted_cell_value(0, 1, 7).unwrap();
    assert_eq!(sum(&model), "100");
    let before = cells(&model);
    for (formula, expected) in [("=SEQUENCE(3,3)", "45"), ("=7", "7")] {
        model
            .update_defined_name("Block", None, "Block", None, formula)
            .unwrap();
        for _ in 0..2 {
            assert_eq!(sum(&model), expected, "{formula}");
            assert_as_evaluated_whole(&model);
            model.undo().unwrap();
            assert_eq!(sum(&model), "100", "{formula}");
            assert_eq!(cells(&model), before, "{formula}");
            model.redo().unwrap();
        }
        model.undo().unwrap();
    }
}
