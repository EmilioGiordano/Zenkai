#![allow(clippy::unwrap_used)]

use crate::{test::user_model::util::new_empty_user_model, UserModel};

#[test]
fn empty_step_records_history_without_evaluating_or_changing_cells() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "2").unwrap();
    model.set_user_input(0, 1, 2, "=A1*3").unwrap();
    let before_evals = model.get_model().formula_evaluations();
    let before_full = model.get_model().full_evaluations();
    let before_depth = model.undo_depth();

    model.push_empty_step();

    assert_eq!(model.undo_depth(), before_depth + 1);
    assert!(model.can_undo());
    assert!(!model.can_redo());
    assert_eq!(model.get_model().formula_evaluations(), before_evals);
    assert_eq!(model.get_model().full_evaluations(), before_full);
    let undo = model.undo_cells().unwrap();
    assert!(undo.areas.is_empty() && undo.sheets.is_empty());
    assert_eq!(model.sheets_moved_by_undo(), Some(Vec::new()));
    assert_eq!(model.lines_moved_by_undo(), Some(Vec::new()));
    assert!(!model.undo_moves_lines());

    model.undo().unwrap();
    assert_eq!(model.undo_depth(), before_depth);
    assert!(model.can_redo());
    assert_eq!(model.get_model().formula_evaluations(), before_evals);
    assert_eq!(model.get_model().full_evaluations(), before_full);
    let redo = model.redo_cells().unwrap();
    assert!(redo.areas.is_empty() && redo.sheets.is_empty());
    assert_eq!(model.sheets_moved_by_redo(), Some(Vec::new()));
    assert_eq!(model.lines_moved_by_redo(), Some(Vec::new()));
    assert!(!model.redo_moves_lines());

    model.redo().unwrap();
    assert_eq!(model.undo_depth(), before_depth + 1);
    assert_eq!(model.get_model().formula_evaluations(), before_evals);
    assert_eq!(model.get_model().full_evaluations(), before_full);
    assert_eq!(model.get_formatted_cell_value(0, 1, 2), Ok("6".to_string()));
}

#[test]
fn empty_step_clears_redo_and_joins_an_edit_group() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.undo().unwrap();
    assert!(model.can_redo());

    model.push_empty_step();
    assert!(!model.can_redo());
    assert_eq!(model.undo_depth(), 1);

    model.begin_edit_group().unwrap();
    model.push_empty_step();
    model.end_edit_group().unwrap();
    assert_eq!(model.undo_depth(), 2);

    model.begin_edit_group().unwrap();
    model.set_user_input(0, 1, 1, "5").unwrap();
    model.push_empty_step();
    model.end_edit_group().unwrap();
    assert_eq!(model.undo_depth(), 3);

    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 1), Ok("".to_string()));
    assert_eq!(model.undo_depth(), 2);

    model.begin_edit_group().unwrap();
    model.push_empty_step();
    model.abandon_edit_group().unwrap();
    assert_eq!(model.undo_depth(), 2);
}

#[test]
fn empty_step_survives_history_serialization_and_history_limit() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.push_empty_step();
    model.weigh_undo_step(1024);
    let bytes = model.to_bytes_with_history().unwrap();

    let mut restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    assert_eq!(restored.undo_depth(), 2);
    let restored_undo = restored.undo_cells().unwrap();
    assert!(restored_undo.areas.is_empty() && restored_undo.sheets.is_empty());
    restored.undo().unwrap();
    assert_eq!(restored.undo_depth(), 1);
    assert!(restored.can_redo());

    restored.limit_history(1);
    assert_eq!(restored.dropped_steps(), 0);
    restored.push_empty_step();
    assert_eq!(restored.dropped_steps(), 1);
}
