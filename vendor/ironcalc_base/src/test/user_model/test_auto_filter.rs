#![allow(clippy::unwrap_used)]

use crate::auto_filter::{FilterFrames, FlippedRows, LineMove};
use crate::test::util::new_empty_model;
use crate::types::{AutoFilter, FilterColumn, FilterCriteria, SortCondition, SortState};
use crate::UserModel;

fn filter() -> AutoFilter {
    AutoFilter {
        first_row: 2,
        first_column: 2,
        last_row: 10,
        last_column: 4,
        columns: vec![FilterColumn {
            column: 1,
            criteria: FilterCriteria::Values {
                values: vec!["a".to_string()],
                blank: false,
            },
            hidden_button: false,
            show_button: true,
        }],
        filtered_rows: vec![4, 7],
        kept_rows: Vec::new(),
        sort_state: Some(SortState {
            first_row: 3,
            first_column: 2,
            last_row: 10,
            last_column: 4,
            conditions: vec![SortCondition {
                first_row: 3,
                first_column: 3,
                last_row: 10,
                last_column: 3,
                descending: true,
                attributes: String::new(),
            }],
            attributes: String::new(),
            extensions: String::new(),
        }),
        extensions: String::new(),
    }
}

fn filter_of(model: &UserModel) -> Option<AutoFilter> {
    model.get_auto_filter(0).unwrap().cloned()
}

#[test]
fn setting_a_filter_is_undone_and_redone() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_auto_filter(0, Some(filter())).unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
    model.undo().unwrap();
    assert_eq!(filter_of(&model), None);
    model.redo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
}

#[test]
fn an_invalid_filter_is_refused() {
    let mut model = UserModel::from_model(new_empty_model());
    let mut outside = filter();
    outside.columns[0].column = 3;
    assert!(model.set_auto_filter(0, Some(outside)).is_err());
    let mut header = filter();
    header.filtered_rows = vec![2];
    assert!(model.set_auto_filter(0, Some(header)).is_err());
    assert_eq!(filter_of(&model), None);
}

#[test]
fn a_sort_outside_the_sheet_makes_a_filter_invalid() {
    let mut model = UserModel::from_model(new_empty_model());
    let mut sorted_nowhere = filter();
    if let Some(state) = &mut sorted_nowhere.sort_state {
        state.conditions[0].last_row = i32::MAX;
    }
    assert!(model.set_auto_filter(0, Some(sorted_nowhere)).is_err());
}

#[test]
fn a_decoded_workbook_with_an_invalid_filter_is_refused_not_a_panic() {
    let mut model = new_empty_model();
    let mut outside = filter();
    outside.last_row = i32::MAX;
    model.workbook.worksheets[0].auto_filter = Some(outside);
    let bytes = model.to_bytes();
    assert!(UserModel::from_bytes(&bytes, "en").is_err());
    let mut model = new_empty_model();
    model.workbook.worksheets[0].auto_filter = Some(filter());
    assert!(UserModel::from_bytes(&model.to_bytes(), "en").is_ok());
}

#[test]
fn columns_far_outside_the_sheet_are_invalid_not_an_overflow() {
    let mut wide = filter();
    wide.first_column = i32::MIN;
    wide.last_column = i32::MAX;
    assert!(!wide.is_valid());
}

#[test]
fn a_dump_whose_history_puts_back_an_invalid_filter_is_refused() {
    let mut model = new_empty_model();
    model.new_sheet();
    let mut outside = filter();
    outside.last_row = i32::MAX;
    model.workbook.worksheets[1].auto_filter = Some(outside);
    let mut model = UserModel::from_model(model);
    model.delete_sheet(1).unwrap();
    let bytes = model.to_bytes_with_history().unwrap();
    assert!(UserModel::from_bytes_with_history(&bytes, "en").is_err());
}

#[test]
fn scattered_rows_are_hidden_as_one_step_and_undo_leaves_no_entry() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_rows_height(0, 5, 5, 30.0).unwrap();
    let rows_before = model.get_model().workbook.worksheets[0].rows.clone();
    model
        .set_scattered_rows_hidden(0, &[(3, true), (5, true), (8, true), (9, false)])
        .unwrap();
    for (row, hidden) in [(3, true), (4, false), (5, true), (8, true), (9, false)] {
        assert_eq!(model.get_model().is_row_hidden(0, row), Ok(hidden), "{row}");
    }
    model.undo().unwrap();
    assert_eq!(model.get_model().workbook.worksheets[0].rows, rows_before);
    model.redo().unwrap();
    assert_eq!(model.get_model().is_row_hidden(0, 8), Ok(true));
    model.set_scattered_rows_hidden(0, &[(8, false)]).unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_model().is_row_hidden(0, 8), Ok(true));
    assert!(model.set_scattered_rows_hidden(0, &[(0, true)]).is_err());
}

#[test]
fn rows_and_columns_move_the_filter_and_undo_brings_it_back() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_auto_filter(0, Some(filter())).unwrap();

    model.insert_rows(0, 5, 2).unwrap();
    let moved = filter_of(&model).unwrap();
    assert_eq!((moved.first_row, moved.last_row), (2, 12));
    assert_eq!(moved.filtered_rows, [4, 9]);
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
    model.redo().unwrap();
    model.undo().unwrap();

    model.delete_rows(0, 1, 1).unwrap();
    let moved = filter_of(&model).unwrap();
    assert_eq!((moved.first_row, moved.last_row), (1, 9));
    assert_eq!(moved.filtered_rows, [3, 6]);
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));

    model.delete_rows(0, 2, 9).unwrap();
    assert_eq!(filter_of(&model), None);
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));

    model.delete_columns(0, 3, 1).unwrap();
    let moved = filter_of(&model).unwrap();
    assert_eq!((moved.first_column, moved.last_column), (2, 3));
    assert!(moved.columns.is_empty());
    assert_eq!(moved.sort_state, None);
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));

    model.insert_columns(0, 3, 1).unwrap();
    let moved = filter_of(&model).unwrap();
    assert_eq!((moved.first_column, moved.last_column), (2, 5));
    assert_eq!(moved.columns[0].column, 2);
    assert_eq!(moved.sort_state.unwrap().conditions[0].first_column, 4);
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
}

#[test]
fn lines_past_the_filter_leave_it_alone() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_auto_filter(0, Some(filter())).unwrap();
    model.insert_rows(0, 11, 3).unwrap();
    model.delete_columns(0, 5, 2).unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
}

#[test]
fn deleting_a_sheet_and_undoing_brings_its_filter_back() {
    let mut model = UserModel::from_model(new_empty_model());
    model.new_sheet().unwrap();
    model.set_auto_filter(1, Some(filter())).unwrap();
    model.delete_sheet(1).unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_auto_filter(1).unwrap(), Some(&filter()));
}

#[test]
fn a_move_keeps_every_index_in_order() {
    let insert = LineMove::Insert { at: 3, count: 2 };
    let delete = LineMove::Delete { at: 3, count: 2 };
    let base = filter();
    assert!(base.with_rows_moved(insert).unwrap().is_valid());
    assert!(base.with_rows_moved(delete).unwrap().is_valid());
    assert!(base.with_columns_moved(insert).unwrap().is_valid());
    assert!(base.with_columns_moved(delete).unwrap().is_valid());
    // Rows pushed past the last row of the sheet leave the range.
    let pushed = base
        .with_rows_moved(LineMove::Insert {
            at: 1,
            count: 1_048_570,
        })
        .unwrap();
    assert_eq!(pushed.last_row, 1_048_576);
    assert!(pushed.is_valid());
}

#[test]
fn hidden_rows_inside_a_filter_with_criteria_count_as_filtered() {
    let mut model = new_empty_model();
    let sheet = &mut model.workbook.worksheets[0];
    sheet.set_row_hidden(1, true).unwrap();
    sheet.set_row_hidden(6, true).unwrap();
    sheet.set_row_hidden(12, true).unwrap();
    let mut unfiltered = filter();
    unfiltered.filtered_rows = vec![];
    sheet.auto_filter = Some(unfiltered.clone());
    sheet.mark_filtered_rows();
    assert_eq!(sheet.auto_filter.as_ref().unwrap().filtered_rows, [6]);
    unfiltered.columns.clear();
    sheet.auto_filter = Some(unfiltered);
    sheet.mark_filtered_rows();
    assert!(sheet.auto_filter.as_ref().unwrap().filtered_rows.is_empty());
}

// The filter of `filter()` with its rows 4 and 7 hidden, as the filter hid them.
fn filtered_model() -> UserModel<'static> {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_auto_filter(0, Some(filter())).unwrap();
    model
        .set_scattered_rows_hidden(0, &[(4, true), (7, true)])
        .unwrap();
    model
}

fn hidden(model: &UserModel, row: i32) -> bool {
    model.get_model().is_row_hidden(0, row).unwrap()
}

#[test]
fn a_step_stores_the_rows_it_changes_and_replays_both_lists_exactly() {
    let mut before = filter();
    before.kept_rows = vec![4];
    let mut after = filter();
    after.filtered_rows = vec![4, 8, 9];
    let flipped = FlippedRows::between(Some(&before), Some(&after));
    assert_eq!(flipped.filtered, [7, 8, 9]);
    assert_eq!(flipped.kept, [4]);
    // Only the lists change, so the step stores no criteria.
    assert_eq!(
        FilterFrames::between(Some(&before), Some(&after)),
        FilterFrames::Same
    );
    let mut unsorted = after.clone();
    unsorted.sort_state = None;
    assert_eq!(
        FilterFrames::between(Some(&after), Some(&unsorted)),
        FilterFrames::Changed {
            old_value: Some(Box::new(after.frame())),
            new_value: Some(Box::new(unsorted.frame())),
        }
    );
    assert_eq!(
        flipped.applied(Some(&after.frame()), Some(&before)),
        Some(after.clone())
    );
    assert_eq!(
        flipped.applied(Some(&before.frame()), Some(&after)),
        Some(before.clone())
    );

    let mut model = UserModel::from_model(new_empty_model());
    model.set_auto_filter(0, Some(before.clone())).unwrap();
    model.set_auto_filter(0, Some(after.clone())).unwrap();
    model.set_auto_filter(0, None).unwrap();
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(after.clone()));
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(before.clone()));
    model.undo().unwrap();
    assert_eq!(filter_of(&model), None);
    model.redo().unwrap();
    model.redo().unwrap();
    assert_eq!(filter_of(&model), Some(after));
}

#[test]
fn a_row_shown_by_hand_leaves_the_filter_and_undo_puts_it_back() {
    let mut model = filtered_model();
    model.set_rows_hidden(0, 3, 5, false).unwrap();
    assert!(!hidden(&model, 4));
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [7]);
    model.undo().unwrap();
    assert!(hidden(&model, 4));
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [4, 7]);
    model.redo().unwrap();
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [7]);
}

#[test]
fn a_row_shown_in_bulk_leaves_the_filter_in_the_same_undo_step() {
    let mut model = filtered_model();
    model.set_rows_hidden_in_bulk(0, 3, 5, false).unwrap();
    assert!(!hidden(&model, 4));
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [7]);
    model.undo().unwrap();
    assert!(hidden(&model, 4));
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [4, 7]);
    model.redo().unwrap();
    assert!(!hidden(&model, 4));
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [7]);

    model.set_rows_hidden_in_bulk(0, 8, 9, true).unwrap();
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [7]);
}

#[test]
fn rows_shown_last_row_first_change_nothing_and_never_panic() {
    let mut model = filtered_model();
    model.set_rows_hidden(0, 5, 3, false).unwrap();
    model.set_rows_hidden_in_bulk(0, 8, 3, false).unwrap();
    assert!(hidden(&model, 4) && hidden(&model, 7));
    assert_eq!(filter_of(&model).unwrap().filtered_rows, [4, 7]);
}

#[test]
fn a_filtered_row_that_becomes_the_header_is_shown() {
    let mut model = filtered_model();
    // Rows 2 and 3 go: row 4 is the header now and row 7 the fifth.
    model.delete_rows(0, 2, 2).unwrap();
    let moved = filter_of(&model).unwrap();
    assert_eq!((moved.first_row, moved.last_row), (2, 8));
    assert_eq!(moved.filtered_rows, [5]);
    assert!(!hidden(&model, 2));
    assert!(hidden(&model, 5));
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
    assert!(hidden(&model, 4) && hidden(&model, 7));
}

#[test]
fn deleting_the_last_criterion_or_every_column_shows_the_rows_it_hid() {
    let mut model = filtered_model();
    model.delete_columns(0, 3, 1).unwrap();
    let moved = filter_of(&model).unwrap();
    assert!(moved.filtered_rows.is_empty());
    assert!(!hidden(&model, 4) && !hidden(&model, 7));
    model.undo().unwrap();
    assert_eq!(filter_of(&model), Some(filter()));
    assert!(hidden(&model, 4) && hidden(&model, 7));

    model.delete_columns(0, 2, 3).unwrap();
    assert_eq!(filter_of(&model), None);
    assert!(!hidden(&model, 4) && !hidden(&model, 7));
    model.undo().unwrap();
    assert!(hidden(&model, 4) && hidden(&model, 7));
}

#[test]
fn kept_rows_are_marked_on_open_and_follow_rows_and_their_rules() {
    let mut model = new_empty_model();
    let sheet = &mut model.workbook.worksheets[0];
    sheet.set_row_hidden(6, true).unwrap();
    let mut kept = filter();
    kept.filtered_rows = vec![];
    kept.columns.push(FilterColumn {
        column: 2,
        criteria: FilterCriteria::Kept("<top10/>".to_string()),
        hidden_button: false,
        show_button: true,
    });
    sheet.auto_filter = Some(kept);
    sheet.mark_filtered_rows();
    let marked = sheet.auto_filter.clone().unwrap();
    assert_eq!(marked.kept_rows, [6]);
    let moved = marked
        .with_rows_moved(LineMove::Insert { at: 3, count: 2 })
        .unwrap();
    assert_eq!(moved.kept_rows, [8]);
    // Column 4 holds the kept rule.
    let without_rule = marked
        .with_columns_moved(LineMove::Delete { at: 4, count: 1 })
        .unwrap();
    assert!(without_rule.kept_rows.is_empty());
    assert_eq!(without_rule.filtered_rows, [6]);
    let mut outside = marked;
    outside.kept_rows = vec![2];
    assert!(!outside.is_valid());
}
