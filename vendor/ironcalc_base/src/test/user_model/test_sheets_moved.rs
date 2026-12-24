#![allow(clippy::unwrap_used)]

use crate::{test::user_model::util::new_empty_user_model, MovedLines};

#[test]
fn the_next_undo_and_redo_say_which_sheets_get_rows_or_columns_moved() {
    let mut model = new_empty_user_model();
    assert_eq!(model.sheets_moved_by_undo(), Some(vec![]));
    assert_eq!(model.sheets_moved_by_redo(), Some(vec![]));
    model.new_sheet().unwrap();
    assert_eq!(model.sheets_moved_by_undo(), None);
    model.set_user_input(1, 1, 1, "1").unwrap();
    assert_eq!(model.sheets_moved_by_undo(), Some(vec![]));
    model.insert_rows(1, 3, 1).unwrap();
    assert_eq!(model.sheets_moved_by_undo(), Some(vec![1]));
    model.undo().unwrap();
    assert_eq!(model.sheets_moved_by_undo(), Some(vec![]));
    assert_eq!(model.sheets_moved_by_redo(), Some(vec![1]));
    model.redo().unwrap();
    model.delete_columns(0, 2, 1).unwrap();
    assert_eq!(model.sheets_moved_by_undo(), Some(vec![0]));
    model.undo().unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.sheets_moved_by_undo(), None);
    assert_eq!(model.sheets_moved_by_redo(), Some(vec![]));
}

fn lines(sheet: u32, rows: bool, inserted: bool, first: i32, count: i32) -> MovedLines {
    MovedLines {
        sheet,
        rows,
        inserted,
        first,
        count,
    }
}

#[test]
fn the_next_undo_and_redo_say_which_lines_they_insert_and_delete() {
    let mut model = new_empty_user_model();
    assert_eq!(model.lines_moved_by_undo(), Some(vec![]));
    assert_eq!(model.lines_moved_by_redo(), Some(vec![]));
    model.insert_rows(0, 3, 2).unwrap();
    assert_eq!(
        model.lines_moved_by_undo(),
        Some(vec![lines(0, true, false, 3, 2)])
    );
    model.undo().unwrap();
    assert_eq!(
        model.lines_moved_by_redo(),
        Some(vec![lines(0, true, true, 3, 2)])
    );
    model.delete_columns(0, 4, 1).unwrap();
    assert_eq!(
        model.lines_moved_by_undo(),
        Some(vec![lines(0, false, true, 4, 1)])
    );
}

#[test]
fn a_step_undoes_its_lines_from_the_last_to_the_first() {
    let mut model = new_empty_user_model();
    model.begin_edit_group().unwrap();
    model.insert_rows(0, 5, 1).unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.delete_rows(0, 2, 3).unwrap();
    model.end_edit_group().unwrap();
    assert_eq!(
        model.lines_moved_by_undo(),
        Some(vec![
            lines(0, true, true, 2, 3),
            lines(0, true, false, 5, 1)
        ])
    );
    model.undo().unwrap();
    assert_eq!(
        model.lines_moved_by_redo(),
        Some(vec![
            lines(0, true, true, 5, 1),
            lines(0, true, false, 2, 3)
        ])
    );
}

#[test]
fn a_step_that_moves_lines_elsewhere_or_mixes_them_with_sheets_does_not_say() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    assert_eq!(model.lines_moved_by_undo(), Some(vec![]));
    model.move_rows_action(0, 2, 1, 1).unwrap();
    assert_eq!(model.lines_moved_by_undo(), None);
    model.begin_edit_group().unwrap();
    model.insert_rows(1, 1, 1).unwrap();
    model.delete_sheet(0).unwrap();
    model.end_edit_group().unwrap();
    assert_eq!(model.lines_moved_by_undo(), None);
}
