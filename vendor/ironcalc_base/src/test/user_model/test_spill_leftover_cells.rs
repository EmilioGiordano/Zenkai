#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use crate::constants::LAST_ROW;
use crate::types::Cell;
use crate::{
    expressions::types::Area, test::user_model::util::new_empty_user_model, ClipboardData,
    UserModel,
};

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

fn cell(model: &UserModel, row: i32, column: i32) -> Option<Cell> {
    model
        .get_model()
        .workbook
        .worksheet(0)
        .unwrap()
        .sheet_data
        .get(row, column)
        .cloned()
}

fn last_row(model: &UserModel) -> i32 {
    model
        .get_model()
        .workbook
        .worksheet(0)
        .unwrap()
        .dimension()
        .max_row
}

fn assert_absent(model: &UserModel, rows: std::ops::RangeInclusive<i32>, column: i32) {
    for row in rows {
        assert_eq!(cell(model, row, column), None, "row {row}");
    }
}

fn sequence_of_ten() -> UserModel<'static> {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 1, 2, "=SEQUENCE(A1)").unwrap();
    assert_eq!(last_row(&model), 10);
    model
}

#[test]
fn a_shrinking_spill_removes_the_cells_it_leaves() {
    let mut model = sequence_of_ten();
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 3, 2), Ok("3".to_string()));
    assert_absent(&model, 4..=10, 2);
    assert_eq!(last_row(&model), 3);
}

#[test]
fn a_cell_with_its_own_style_stays_empty_after_the_spill_leaves() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(7, 2, 1, 1), "font.b", "true")
        .unwrap();
    let bold = cell(&model, 7, 2).unwrap().get_style();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 1, 2, "=SEQUENCE(A1)").unwrap();
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_eq!(cell(&model, 7, 2), Some(Cell::EmptyCell { s: bold }));
    assert_absent(&model, 4..=6, 2);
    assert_absent(&model, 8..=10, 2);
}

#[test]
fn a_spill_in_a_styled_column_removes_the_cells_it_leaves() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(1, 2, 1, LAST_ROW), "font.b", "true")
        .unwrap();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 1, 2, "=SEQUENCE(A1)").unwrap();
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_absent(&model, 4..=10, 2);
}

#[test]
fn a_blocked_spill_removes_its_cells_and_spills_again_once_unblocked() {
    let mut model = sequence_of_ten();
    model.set_user_input(0, 5, 2, "x").unwrap();
    assert_eq!(
        model.get_formatted_cell_value(0, 1, 2),
        Ok("#SPILL!".to_string())
    );
    assert_absent(&model, 2..=4, 2);
    assert_absent(&model, 6..=10, 2);
    assert_eq!(last_row(&model), 5);

    model.range_clear_contents(&area(5, 2, 1, 1)).unwrap();
    assert_eq!(
        model.get_formatted_cell_value(0, 10, 2),
        Ok("10".to_string())
    );
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_absent(&model, 4..=10, 2);
    assert_eq!(last_row(&model), 3);
}

#[test]
fn writing_over_the_anchor_removes_its_spill() {
    let mut model = sequence_of_ten();
    model.set_user_input(0, 1, 2, "x").unwrap();
    assert_absent(&model, 2..=10, 2);
    assert_eq!(last_row(&model), 1);
}

#[test]
fn clearing_the_anchor_removes_its_spill() {
    let mut model = sequence_of_ten();
    model.range_clear_contents(&area(1, 2, 1, 1)).unwrap();
    assert_absent(&model, 2..=10, 2);
    assert_eq!(last_row(&model), 1);
}

#[test]
fn undoing_the_anchor_removes_its_spill() {
    let mut model = sequence_of_ten();
    model.undo().unwrap();
    assert_absent(&model, 2..=10, 2);
    assert_eq!(last_row(&model), 1);
}

#[test]
fn deleting_a_column_the_spill_reads_removes_the_cells_it_leaves() {
    let mut model = new_empty_user_model();
    model
        .set_user_input(0, 1, 2, "=SEQUENCE(COLUMNS(D1:H1))")
        .unwrap();
    assert_eq!(last_row(&model), 5);
    model.delete_columns(0, 5, 1).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 4, 2), Ok("4".to_string()));
    assert_absent(&model, 5..=5, 2);
    assert_eq!(last_row(&model), 4);
}

#[test]
fn undo_and_redo_of_the_shrink_restore_the_cells() {
    let mut model = sequence_of_ten();
    model.set_user_input(0, 1, 1, "3").unwrap();
    model.undo().unwrap();
    assert_eq!(
        model.get_formatted_cell_value(0, 10, 2),
        Ok("10".to_string())
    );
    assert_eq!(last_row(&model), 10);
    model.redo().unwrap();
    assert_absent(&model, 4..=10, 2);
    assert_eq!(last_row(&model), 3);
}

#[test]
fn clearing_all_of_the_anchor_removes_its_spill() {
    let mut model = sequence_of_ten();
    model.range_clear_all(&area(1, 2, 1, 1)).unwrap();
    assert_absent(&model, 1..=10, 2);
    assert_eq!(last_row(&model), 1);
}

#[test]
fn cutting_the_anchor_removes_its_spill_at_the_source() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 2, "=SEQUENCE(10)").unwrap();
    model.set_selected_cell(1, 2).unwrap();
    model.set_selected_range(1, 2, 1, 2).unwrap();
    let cut = model.copy_to_clipboard().unwrap();
    model.set_selected_cell(1, 4).unwrap();
    model
        .paste_from_clipboard(0, (1, 2, 1, 2), &cut.data, true)
        .unwrap();
    assert_eq!(
        model.get_formatted_cell_value(0, 10, 4),
        Ok("10".to_string())
    );
    assert_absent(&model, 2..=10, 2);
}

#[test]
fn clearing_the_whole_spill_removes_its_cells() {
    let mut model = sequence_of_ten();
    model.range_clear_contents(&area(1, 2, 1, 10)).unwrap();
    assert_absent(&model, 2..=10, 2);
    assert_eq!(last_row(&model), 1);
}

// B1 spills over B1:B10 and B5 is emptied and filled again before anything is evaluated, so B1
// is still known to reach it.
fn edited_inside_a_spill() -> UserModel<'static> {
    let mut model = sequence_of_ten();
    model.pause_evaluation();
    model.range_clear_contents(&area(5, 2, 1, 1)).unwrap();
    model.set_user_input(0, 5, 2, "kept").unwrap();
    model
}

#[test]
fn an_overwritten_array_leaves_what_was_entered_over_its_spill() {
    type Edit = fn(&mut UserModel);
    let edits: [Edit; 3] = [
        |model| model.set_user_input(0, 1, 2, "7").unwrap(),
        |model| model.range_clear_contents(&area(1, 2, 1, 1)).unwrap(),
        |model| model.range_clear_all(&area(1, 2, 1, 1)).unwrap(),
    ];
    for edit in edits {
        let mut model = edited_inside_a_spill();
        edit(&mut model);
        model.resume_evaluation();
        model.evaluate();
        assert_eq!(
            model.get_formatted_cell_value(0, 5, 2),
            Ok("kept".to_string())
        );
        assert_absent(&model, 2..=4, 2);
        assert_absent(&model, 6..=10, 2);
    }
}

#[test]
fn redo_of_a_group_leaves_what_was_entered_over_a_spill() {
    let mut model = sequence_of_ten();
    model.begin_edit_group().unwrap();
    model.resume_evaluation();
    for (row, text) in [(5, "kept"), (1, "7")] {
        model.set_selected_cell(row, 2).unwrap();
        model.paste_csv_string(&area(row, 2, 1, 1), text).unwrap();
    }
    model.end_edit_group().unwrap();
    model.undo().unwrap();
    assert_eq!(last_row(&model), 10);
    model.redo().unwrap();
    assert_eq!(
        model.get_formatted_cell_value(0, 5, 2),
        Ok("kept".to_string())
    );
    assert_eq!(last_row(&model), 5);
}

// Row 1 with a style of its own in (1, 6), and a formula pasted in (1, 4) of an open group,
// which spills over what the group writes next to it.
fn group_with_a_pasted_spill() -> (UserModel<'static>, ClipboardData) {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 6, 4, "=SEQUENCE(1,3)").unwrap();
    model
        .update_range_style(&area(1, 6, 1, 1), "font.b", "true")
        .unwrap();
    model.set_selected_cell(6, 4).unwrap();
    let copied = model.copy_to_clipboard().unwrap().data;
    model.begin_edit_group().unwrap();
    model.resume_evaluation();
    paste_at(&mut model, 4, &copied);
    assert_eq!(model.get_formatted_cell_value(0, 1, 6), Ok("3".to_string()));
    (model, copied)
}

fn paste_at(model: &mut UserModel, column: i32, copied: &ClipboardData) {
    model.set_selected_cell(1, column).unwrap();
    model
        .paste_from_clipboard(0, (6, 4, 6, 4), copied, false)
        .unwrap();
}

fn assert_row_as_before_the_group(model: &UserModel) {
    for column in (4..=9).filter(|column| *column != 6) {
        assert_eq!(cell(model, 1, column), None, "column {column}");
    }
    assert!(matches!(cell(model, 1, 6), Some(Cell::EmptyCell { .. })));
    assert!(model.get_cell_style(0, 1, 6).unwrap().font.b);
}

#[test]
fn a_paste_into_the_spill_of_its_own_step_keeps_no_value_for_undo() {
    let (mut model, copied) = group_with_a_pasted_spill();
    for column in 5..=6 {
        paste_at(&mut model, column, &copied);
    }
    model.end_edit_group().unwrap();
    model.undo().unwrap();
    assert_row_as_before_the_group(&model);
    model.redo().unwrap();
    model.undo().unwrap();
    assert_row_as_before_the_group(&model);
}

#[test]
fn a_text_paste_into_the_spill_of_its_own_step_keeps_no_value_for_undo() {
    let (mut model, _) = group_with_a_pasted_spill();
    model.set_selected_cell(1, 5).unwrap();
    model.paste_csv_string(&area(1, 5, 2, 1), "7\t8").unwrap();
    model.end_edit_group().unwrap();
    model.undo().unwrap();
    assert_row_as_before_the_group(&model);
}

#[test]
fn a_blank_pasted_over_a_spill_cell_evaluates_the_spill_and_what_reads_it() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 3, "=SEQUENCE(1,4)").unwrap();
    model.set_user_input(0, 3, 1, "=E1*10").unwrap();
    model.set_selected_cell(1, 5).unwrap();
    let assert_spilled = |model: &UserModel| {
        for (row, column, shown) in [(1, 4, "2"), (1, 5, "3"), (1, 6, "4"), (3, 1, "30")] {
            let value = model.get_formatted_cell_value(0, row, column);
            assert_eq!(value, Ok(shown.to_string()), "({row}, {column})");
        }
    };
    let nothing = ClipboardData::from([(6, HashMap::new())]);
    model
        .paste_from_clipboard(0, (6, 5, 6, 5), &nothing, false)
        .unwrap();
    assert_spilled(&model);
    model.undo().unwrap();
    assert_spilled(&model);
    model.redo().unwrap();
    assert_spilled(&model);
}

#[test]
fn a_blank_pasted_over_a_spill_cell_without_evaluating_leaves_no_cell_after_undo() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 3, "=SEQUENCE(1,4)").unwrap();
    model.pause_evaluation();
    model.set_selected_cell(1, 5).unwrap();
    let nothing = ClipboardData::from([(6, HashMap::new())]);
    model
        .paste_from_clipboard(0, (6, 5, 6, 5), &nothing, false)
        .unwrap();
    assert!(matches!(cell(&model, 1, 5), Some(Cell::EmptyCell { .. })));
    model.undo().unwrap();
    model.undo().unwrap();
    for column in 3..=6 {
        assert_eq!(cell(&model, 1, column), None, "column {column}");
    }
}
