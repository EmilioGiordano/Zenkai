#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::UserModel;

#[test]
fn basic() {
    let mut model = new_empty_user_model();

    // Let's put an array formula in C2:F3
    let sheet = 0;
    let row = 1;
    let column = 2;
    let width = 4;
    let height = 2;
    let formula = "={1,2,3,4;5,6,7,8}";
    model
        .set_user_array_formula(sheet, row, column, width, height, formula)
        .unwrap();

    // Check that the formula is correctly set in the top-left cell
    let cell_c2 = model.get_cell_content(sheet, row, column).unwrap();
    assert_eq!(cell_c2, formula);

    // Check D3, for instance
    let cell_d3 = model.get_cell_content(sheet, row + 1, column + 1).unwrap();
    assert_eq!(cell_d3, "6");

    // Let's undo and check that the cells are cleared
    model.undo().unwrap();
    let cell_c2_after_undo = model.get_cell_content(sheet, row, column).unwrap();
    assert_eq!(cell_c2_after_undo, "");
    let cell_d3_after_undo = model.get_cell_content(sheet, row + 1, column + 1).unwrap();
    assert_eq!(cell_d3_after_undo, "");

    // Let's redo and check that the formula is back
    model.redo().unwrap();
    let cell_c2_after_redo = model.get_cell_content(sheet, row, column).unwrap();
    assert_eq!(cell_c2_after_redo, formula);
    let cell_d3_after_redo = model.get_cell_content(sheet, row + 1, column + 1).unwrap();
    assert_eq!(cell_d3_after_redo, "6");
}

// A1 comes before the array in the order of evaluation.
#[test]
fn a_formula_above_an_array_reads_its_other_cells_at_once() {
    let mut model = new_empty_user_model();
    let shown = |model: &UserModel| model.get_formatted_cell_value(0, 1, 1).unwrap();
    model.set_user_input(0, 1, 1, "=B3*2").unwrap();
    model
        .set_user_array_formula(0, 2, 2, 1, 2, "=ROW(B2:B3)")
        .unwrap();
    assert_eq!(shown(&model), "6");
    model.undo().unwrap();
    assert_eq!(shown(&model), "0");
    model.redo().unwrap();
    assert_eq!(shown(&model), "6");
}
