// Spec: a sheet that redo creates again takes the steps recorded on it before, so undoing
// them gives back the formulas they kept, whatever was typed and undone in between.
#![allow(clippy::unwrap_used)]

use ironcalc::base::UserModel;
use ironcalc::base::expressions::types::Area;

type Step = fn(&mut UserModel, u32) -> Result<(), String>;

fn area(sheet: u32) -> Area {
    Area {
        sheet,
        row: 2,
        column: 3,
        width: 1,
        height: 1,
    }
}

// Each of these keeps the cell C2 as it was for its undo.
const EDITS: [(&str, Step); 6] = [
    ("delete rows", |m, sheet| m.delete_rows(sheet, 2, 1)),
    ("delete columns", |m, sheet| m.delete_columns(sheet, 3, 1)),
    ("type over", |m, sheet| m.set_user_input(sheet, 2, 3, "7")),
    ("clear contents", |m, sheet| {
        m.range_clear_contents(&area(sheet))
    }),
    ("clear all", |m, sheet| m.range_clear_all(&area(sheet))),
    ("array formula", |m, sheet| {
        m.set_user_array_formula(sheet, 2, 3, 1, 1, "=B2:B2*2")
    }),
];

fn formula(model: &UserModel, sheet: u32, row: i32, column: i32) -> Result<String, String> {
    model.get_cell_content(sheet, row, column)
}

fn undo_all(model: &mut UserModel) {
    while model.can_undo() {
        model.undo().unwrap();
    }
}

fn redo_all(model: &mut UserModel) {
    while model.can_redo() {
        model.redo().unwrap();
    }
}

// Types a formula and undoes it: the sheet still numbers it, and redo never types it again.
fn type_and_undo(model: &mut UserModel, sheet: u32) {
    model.set_user_input(sheet, 1, 26, "=1+1").unwrap();
    model.undo().unwrap();
}

#[test]
fn undoing_a_delete_on_a_sheet_created_again_gives_back_a_lost_reference() {
    let mut model = UserModel::new_empty("history", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    type_and_undo(&mut model, 1);
    model.set_user_input(1, 1, 3, "=A2").unwrap();
    model.delete_rows(1, 2, 1).unwrap();
    undo_all(&mut model);
    redo_all(&mut model);
    assert_eq!(formula(&model, 1, 1, 3), Ok("=#REF!".to_string()));
    model.undo().unwrap();
    assert_eq!(formula(&model, 1, 1, 3), Ok("=A2".to_string()));
}

#[test]
fn undoing_a_delete_gives_back_a_formula_on_another_sheet_created_again() {
    let mut model = UserModel::new_empty("history", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    type_and_undo(&mut model, 1);
    model.set_user_input(1, 1, 3, "=Sheet1!A2").unwrap();
    model.delete_rows(0, 2, 1).unwrap();
    undo_all(&mut model);
    redo_all(&mut model);
    model.undo().unwrap();
    assert_eq!(formula(&model, 1, 1, 3), Ok("=Sheet1!A2".to_string()));
}

#[test]
fn undoing_an_edit_on_a_sheet_created_again_gives_back_the_formula_it_took() {
    for (name, edit) in EDITS {
        let mut model = UserModel::new_empty("history", "en", "UTC", "en").unwrap();
        model.new_sheet().unwrap();
        type_and_undo(&mut model, 1);
        model.set_user_input(1, 2, 3, "=A2+1").unwrap();
        model.set_user_input(1, 4, 3, "=A4+B4").unwrap();
        edit(&mut model, 1).unwrap();
        undo_all(&mut model);
        redo_all(&mut model);
        model.undo().unwrap();
        assert_eq!(formula(&model, 1, 2, 3), Ok("=A2+1".to_string()), "{name}");
        assert_eq!(formula(&model, 1, 4, 3), Ok("=A4+B4".to_string()), "{name}");
    }
}

// Redo copies the source again, with the formulas the source holds by then and not those typed
// and undone on the copy.
#[test]
fn undoing_an_edit_on_a_copy_made_again_gives_back_the_formula_it_took() {
    for (name, edit) in EDITS {
        let mut model = UserModel::new_empty("history", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 1, 5, "=A1:A3*2").unwrap();
        model.set_user_input(0, 5, 5, "=SUM(A2:A5)").unwrap();
        model.insert_rows(0, 3, 1).unwrap();
        model.duplicate_sheet(0).unwrap();
        type_and_undo(&mut model, 1);
        model.set_user_input(1, 2, 3, "=A2+1").unwrap();
        edit(&mut model, 1).unwrap();
        undo_all(&mut model);
        redo_all(&mut model);
        model.undo().unwrap();
        assert_eq!(formula(&model, 1, 2, 3), Ok("=A2+1".to_string()), "{name}");
        assert_eq!(
            formula(&model, 1, 6, 5),
            Ok("=SUM(A2:A6)".to_string()),
            "{name}"
        );
    }
}

#[test]
fn redo_twice_over_a_new_sheet_keeps_its_formulas() {
    let mut model = UserModel::new_empty("history", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    type_and_undo(&mut model, 1);
    model.set_user_input(1, 2, 3, "=A2+1").unwrap();
    model.delete_rows(1, 2, 1).unwrap();
    for _ in 0..3 {
        undo_all(&mut model);
        redo_all(&mut model);
        model.undo().unwrap();
        assert_eq!(formula(&model, 1, 2, 3), Ok("=A2+1".to_string()));
        model.redo().unwrap();
    }
}
