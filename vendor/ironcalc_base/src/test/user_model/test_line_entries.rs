#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::types::{Col, Row};
use crate::UserModel;

#[test]
fn many_row_heights_are_one_undo_step() {
    let mut model = new_empty_user_model();
    model.set_rows_height(0, 5, 5, 62.5).unwrap();
    let before = model.get_row_height(0, 5).unwrap();
    let heights: Vec<(i32, f64)> = (1..=2000).map(|row| (row, 31.25)).collect();
    model.set_row_heights(0, &heights).unwrap();
    assert_eq!(model.get_row_height(0, 1).unwrap(), 31.25);
    assert_eq!(model.get_row_height(0, 5).unwrap(), 31.25);
    assert_eq!(model.get_row_height(0, 2000).unwrap(), 31.25);
    assert_eq!(model.get_row_height(0, 2001).unwrap(), 25.0);

    model.undo().unwrap();
    assert_eq!(model.get_row_height(0, 1).unwrap(), 25.0);
    assert_eq!(model.get_row_height(0, 5).unwrap(), before);
    model.redo().unwrap();
    assert_eq!(model.get_row_height(0, 1000).unwrap(), 31.25);
    model.undo().unwrap();
    model.undo().unwrap();
    assert!(!model.can_undo());
}

#[test]
fn a_height_edit_keeps_the_rows_style_and_hidden_state() {
    let mut model = new_empty_user_model();
    model.set_rows_hidden(0, 3, 3, true).unwrap();
    model.set_row_heights(0, &[(3, 62.5)]).unwrap();
    assert_eq!(model.get_row_height(0, 3).unwrap(), 0.0);
    model.set_rows_hidden(0, 3, 3, false).unwrap();
    assert_eq!(model.get_row_height(0, 3).unwrap(), 62.5);
}

#[test]
fn hiding_a_range_of_rows_is_one_undo_step_and_showing_it_leaves_no_new_entries() {
    let mut model = new_empty_user_model();
    model.set_rows_height(0, 4, 4, 62.5).unwrap();
    model.set_rows_hidden_in_bulk(0, 2, 6, true).unwrap();
    for row in 2..=6 {
        assert!(model.model.is_row_hidden(0, row).unwrap(), "{row}");
    }
    assert!(!model.model.is_row_hidden(0, 7).unwrap());
    model.set_rows_hidden_in_bulk(0, 1, 100, false).unwrap();
    assert!(!model.model.is_row_hidden(0, 4).unwrap());
    assert_eq!(model.get_row_height(0, 4).unwrap(), 62.5);
    model.undo().unwrap();
    model.undo().unwrap();
    for row in 2..=6 {
        assert!(!model.model.is_row_hidden(0, row).unwrap(), "{row}");
    }
    assert_eq!(model.get_row_height(0, 4).unwrap(), 62.5);
    assert_eq!(model.get_row_height(0, 2).unwrap(), 25.0);
    model.undo().unwrap();
    assert_eq!(model.get_row_height(0, 4).unwrap(), 25.0);
}

#[test]
fn hiding_rows_in_bulk_recalculates_subtotal() {
    let mut model = new_empty_user_model();
    for row in 1..=3 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model
        .set_user_input(0, 4, 1, "=SUBTOTAL(109,A1:A3)")
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "6");
    model.set_rows_hidden_in_bulk(0, 2, 2, true).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "4");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "6");
}

#[test]
fn a_run_of_columns_takes_a_width_and_keeps_style_and_hidden_state() {
    let mut model = new_empty_user_model();
    model.set_columns_width(0, 3, 3, 135.0).unwrap();
    model.set_columns_hidden(0, 4, 4, true).unwrap();
    model.set_column_widths(0, &[(2, 5, 180.0)]).unwrap();
    for column in [2, 3, 5] {
        assert_eq!(
            model.get_column_width(0, column).unwrap(),
            180.0,
            "{column}"
        );
    }
    assert!(model.model.is_column_hidden(0, 4).unwrap());
    assert_eq!(model.get_column_width(0, 6).unwrap(), 90.0);
    model.undo().unwrap();
    assert_eq!(model.get_column_width(0, 2).unwrap(), 90.0);
    assert_eq!(model.get_column_width(0, 3).unwrap(), 135.0);
    assert!(model.model.is_column_hidden(0, 4).unwrap());
    model.redo().unwrap();
    assert_eq!(model.get_column_width(0, 5).unwrap(), 180.0);
}

#[test]
fn a_run_inside_a_wide_entry_cuts_it_and_undo_gives_the_columns_back() {
    let mut model = new_empty_user_model();
    model.set_columns_width(0, 1, 20, 135.0).unwrap();
    model.set_column_widths(0, &[(5, 8, 270.0)]).unwrap();
    assert_eq!(model.get_column_width(0, 4).unwrap(), 135.0);
    assert_eq!(model.get_column_width(0, 6).unwrap(), 270.0);
    assert_eq!(model.get_column_width(0, 9).unwrap(), 135.0);
    model.undo().unwrap();
    for column in 1..=20 {
        assert_eq!(
            model.get_column_width(0, column).unwrap(),
            135.0,
            "{column}"
        );
    }
}

#[test]
fn a_whole_sheet_run_of_columns_leaves_a_few_entries() {
    let mut model = new_empty_user_model();
    model.set_column_widths(0, &[(1, 16384, 180.0)]).unwrap();
    assert_eq!(model.get_column_width(0, 1).unwrap(), 180.0);
    assert_eq!(model.get_column_width(0, 16384).unwrap(), 180.0);
    let columns = model.get_model().workbook.worksheet(0).unwrap().cols.len();
    assert_eq!(columns, 1);
}

#[test]
fn a_bad_size_is_refused() {
    let mut model = new_empty_user_model();
    assert!(model.set_row_heights(0, &[(1, f64::NAN)]).is_err());
    assert!(model.set_row_heights(0, &[(1, -1.0)]).is_err());
    assert!(model
        .set_column_widths(0, &[(1, 2, f64::INFINITY)])
        .is_err());
    assert!(!model.can_undo());
}

#[test]
fn the_edit_group_can_be_told_from_a_loose_edit() {
    let mut model = new_empty_user_model();
    assert!(!model.is_edit_group_open());
    model.begin_edit_group().unwrap();
    assert!(model.is_edit_group_open());
    model.end_edit_group().unwrap();
    assert!(!model.is_edit_group_open());
}

#[test]
fn bulk_diffs_travel_to_another_model() {
    let mut model = new_empty_user_model();
    model.set_row_heights(0, &[(2, 62.5), (3, 62.5)]).unwrap();
    model.set_column_widths(0, &[(2, 3, 180.0)]).unwrap();
    let queue = model.flush_send_queue();
    let mut other = new_empty_user_model();
    other.apply_external_diffs(&queue).unwrap();
    assert_eq!(other.get_row_height(0, 3).unwrap(), 62.5);
    assert_eq!(other.get_column_width(0, 3).unwrap(), 180.0);
}

fn column(min: i32, max: i32, width: f64) -> Col {
    Col {
        min,
        max,
        width,
        custom_width: true,
        hidden: false,
        style: None,
    }
}

fn columns_of(model: &UserModel) -> Vec<Col> {
    model
        .get_model()
        .workbook
        .worksheet(0)
        .unwrap()
        .cols
        .clone()
}

fn rows_of(model: &UserModel) -> Vec<Row> {
    model
        .get_model()
        .workbook
        .worksheet(0)
        .unwrap()
        .rows
        .clone()
}

fn row(r: i32, height: f64, hidden: bool) -> Row {
    Row {
        r,
        height,
        has_height: true,
        custom_format: false,
        custom_height: true,
        s: 0,
        hidden,
    }
}

// As both readers make a row the file gives no `ht`.
fn without_height(r: i32, hidden: bool) -> Row {
    Row {
        has_height: false,
        custom_height: false,
        ..row(r, 14.5, hidden)
    }
}

#[test]
fn showing_rows_takes_back_the_entries_hiding_gave_and_undo_and_redo_give_them_again() {
    let mut model = new_empty_user_model();
    model.set_rows_height(0, 4, 4, 62.5).unwrap();
    let before = rows_of(&model);
    let wanted = |hidden| [(2, hidden), (4, hidden), (6, hidden)];

    model.set_scattered_rows_hidden(0, &wanted(true)).unwrap();
    let hidden = rows_of(&model);
    assert_eq!(hidden.len(), 3);
    model.set_scattered_rows_hidden(0, &wanted(false)).unwrap();
    assert_eq!(rows_of(&model), before);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), hidden);
    model.redo().unwrap();
    assert_eq!(rows_of(&model), before);

    model.set_rows_hidden_in_bulk(0, 2, 6, true).unwrap();
    model.set_rows_hidden_in_bulk(0, 2, 6, false).unwrap();
    assert_eq!(rows_of(&model), before);
    model.undo().unwrap();
    assert_eq!(rows_of(&model).len(), 5);
    model.redo().unwrap();
    assert_eq!(rows_of(&model), before);
}

#[test]
fn a_row_the_file_hides_without_a_height_has_no_entry_once_shown_and_one_with_a_height_keeps_it() {
    let mut model = new_empty_user_model();
    let file_rows = vec![
        without_height(3, true),
        Row {
            has_height: true,
            ..without_height(5, true)
        },
        without_height(8, true),
        row(8, 30.0, false),
    ];
    model.model.workbook.worksheet_mut(0).unwrap().rows = file_rows.clone();

    model
        .set_scattered_rows_hidden(0, &[(3, false), (5, false), (8, false)])
        .unwrap();
    let shown = rows_of(&model);
    let numbers: Vec<i32> = shown.iter().map(|entry| entry.r).collect();
    assert_eq!(numbers, [5, 8, 8]);
    assert!(!shown[0].hidden && !shown[1].hidden);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), file_rows);
}

#[test]
fn an_edit_leaves_overlapping_entries_in_order_and_undo_restores_them_exactly() {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().cols = vec![
        column(1, 20, 15.0),
        column(5, 10, 20.0),
        column(30, 40, 12.0),
    ];
    let before = columns_of(&model);
    assert_eq!(model.get_column_width(0, 6).unwrap(), 135.0);

    model.set_column_widths(0, &[(50, 52, 180.0)]).unwrap();
    assert_eq!(columns_of(&model)[..3], before[..]);
    assert_eq!(model.get_column_width(0, 6).unwrap(), 135.0);

    model.set_column_widths(0, &[(8, 12, 270.0)]).unwrap();
    assert_eq!(model.get_column_width(0, 6).unwrap(), 135.0);
    assert_eq!(model.get_column_width(0, 9).unwrap(), 270.0);
    assert_eq!(model.get_column_width(0, 15).unwrap(), 135.0);

    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(columns_of(&model), before);
}

#[test]
fn undoing_a_run_inside_a_wide_entry_gives_back_the_one_entry() {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().cols = vec![column(1, 20, 15.0)];
    model.set_column_widths(0, &[(5, 8, 270.0)]).unwrap();
    assert_eq!(columns_of(&model).len(), 3);
    model.undo().unwrap();
    assert_eq!(columns_of(&model), [column(1, 20, 15.0)]);
}

#[test]
fn the_first_of_two_entries_for_a_row_is_the_one_that_is_sized_and_undo_restores_both() {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().rows = vec![
        row(2, 10.0, false),
        row(3, 10.0, false),
        row(3, 20.0, false),
    ];
    let before = rows_of(&model);
    assert_eq!(model.get_row_height(0, 3).unwrap(), 15.625);
    model.set_row_heights(0, &[(3, 62.5)]).unwrap();
    assert_eq!(model.get_row_height(0, 3).unwrap(), 62.5);
    let after = rows_of(&model);
    assert_eq!(after.len(), 3);
    assert_eq!(after[2], before[2]);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
    model.redo().unwrap();
    assert_eq!(rows_of(&model), after);
}

#[test]
fn hiding_and_showing_follow_the_first_entry_of_a_row_that_has_two() {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().rows =
        vec![row(3, 10.0, false), row(3, 20.0, true)];
    let before = rows_of(&model);
    model.set_rows_hidden_in_bulk(0, 3, 3, true).unwrap();
    assert!(model.model.is_row_hidden(0, 3).unwrap());
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
    assert!(!model.model.is_row_hidden(0, 3).unwrap());

    model.model.workbook.worksheet_mut(0).unwrap().rows =
        vec![row(3, 10.0, true), row(3, 20.0, false)];
    let hidden = rows_of(&model);
    model.set_rows_hidden_in_bulk(0, 3, 3, false).unwrap();
    assert!(!model.model.is_row_hidden(0, 3).unwrap());
    model.undo().unwrap();
    assert_eq!(rows_of(&model), hidden);
}

// The entries as a file can list them, read the way a file is.
fn loaded(rows: Vec<Row>) -> UserModel<'static> {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().rows = rows;
    UserModel::from_bytes(&model.to_bytes(), "en").unwrap()
}

#[test]
fn a_new_row_entry_takes_its_place_in_row_order() {
    let mut model = loaded(vec![
        row(9, 10.0, false),
        row(2, 10.0, false),
        row(5, 10.0, false),
    ]);
    model.set_row_heights(0, &[(2, 62.5), (7, 62.5)]).unwrap();
    let order: Vec<i32> = rows_of(&model).iter().map(|row| row.r).collect();
    assert_eq!(order, [2, 5, 7, 9]);
}

#[test]
fn hiding_columns_in_bulk_is_one_undo_step_and_showing_them_leaves_only_what_has_a_say() {
    let mut model = new_empty_user_model();
    let styled = Col {
        min: 3,
        max: 3,
        width: 10.0,
        custom_width: false,
        hidden: false,
        style: Some(1),
    };
    model.model.workbook.worksheet_mut(0).unwrap().cols = vec![styled.clone()];
    model.set_columns_hidden_in_bulk(0, 2, 4, true).unwrap();
    for at in 2..=4 {
        assert_eq!(model.get_column_width(0, at).unwrap(), 0.0, "{at}");
    }
    assert_eq!(model.get_column_width(0, 5).unwrap(), 90.0);
    model.set_columns_hidden_in_bulk(0, 2, 4, false).unwrap();
    assert_eq!(columns_of(&model), [styled.clone()]);
    model.undo().unwrap();
    assert_eq!(model.get_column_width(0, 2).unwrap(), 0.0);
    model.undo().unwrap();
    assert_eq!(columns_of(&model), [styled]);
}

#[test]
fn hostile_overlapping_entries_are_resolved_without_visiting_every_column_of_each() {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().cols =
        (0..16_384).map(|_| column(1, 16_383, 15.0)).collect();
    model.set_column_widths(0, &[(1, 16_384, 180.0)]).unwrap();
    assert_eq!(model.get_column_width(0, 16_384).unwrap(), 180.0);
}

#[test]
fn a_duplicate_row_read_after_another_row_moves_behind_its_first_on_load() {
    let mut model = loaded(vec![
        row(3, 10.0, false),
        row(5, 10.0, false),
        row(3, 20.0, false),
    ]);
    let before = rows_of(&model);
    assert_eq!(
        before,
        [
            row(3, 10.0, false),
            row(3, 20.0, false),
            row(5, 10.0, false)
        ]
    );
    assert_eq!(model.get_row_height(0, 3).unwrap(), 15.625);
    model.set_row_heights(0, &[(3, 62.5)]).unwrap();
    let after = rows_of(&model);
    assert_eq!(after[1..], before[1..]);
    assert_eq!(after[0].r, 3);
    assert_eq!(model.get_row_height(0, 3).unwrap(), 62.5);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
    model.redo().unwrap();
    assert_eq!(rows_of(&model), after);
    model.undo().unwrap();
    model.set_rows_hidden_in_bulk(0, 3, 3, true).unwrap();
    assert_eq!(rows_of(&model)[1..], before[1..]);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
}

#[test]
fn a_row_that_got_an_entry_loses_it_and_the_others_do_not_move_on_undo() {
    let mut model = loaded(vec![
        row(3, 10.0, false),
        row(5, 10.0, false),
        row(3, 20.0, false),
    ]);
    let before = rows_of(&model);
    model.set_row_heights(0, &[(4, 62.5)]).unwrap();
    let order: Vec<i32> = rows_of(&model).iter().map(|row| row.r).collect();
    assert_eq!(order, [3, 3, 4, 5]);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
}

fn hide_and_show_keep(entry: Col) {
    let mut model = new_empty_user_model();
    model.model.workbook.worksheet_mut(0).unwrap().cols = vec![entry.clone()];
    model.set_columns_hidden_in_bulk(0, 2, 2, true).unwrap();
    assert_eq!(model.get_column_width(0, 2).unwrap(), 0.0);
    model.set_columns_hidden_in_bulk(0, 2, 2, false).unwrap();
    assert_eq!(columns_of(&model), [entry.clone()]);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(columns_of(&model), [entry]);
}

#[test]
fn hiding_and_showing_a_column_gives_back_the_entry_it_had() {
    // A width the file gives without customWidth.
    hide_and_show_keep(Col {
        custom_width: false,
        ..column(2, 2, 15.0)
    });
    // A width set to 70 px, which is the default width stored.
    hide_and_show_keep(column(2, 2, 10.0));
    hide_and_show_keep(Col {
        style: Some(1),
        ..column(2, 2, 7.0)
    });
}

#[test]
fn showing_a_column_hidden_with_no_entry_before_leaves_none() {
    let mut model = new_empty_user_model();
    model.set_columns_hidden_in_bulk(0, 2, 4, true).unwrap();
    assert_eq!(columns_of(&model).len(), 1);
    model.set_columns_hidden_in_bulk(0, 2, 4, false).unwrap();
    assert!(columns_of(&model).is_empty());
}

#[test]
fn an_edit_that_changes_nothing_is_still_one_undo_step() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_columns_hidden_in_bulk(0, 1, 1, false).unwrap();
    model.set_rows_hidden_in_bulk(0, 1, 1, false).unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "1");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "");
}

#[test]
fn clearing_column_styles_keeps_widths_hidden_columns_and_cells_and_undoes_exactly() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 2, 2, "kept").unwrap();
    let default_width =
        crate::constants::DEFAULT_COLUMN_WIDTH / crate::constants::COLUMN_WIDTH_FACTOR;
    let worksheet = model.model.workbook.worksheet_mut(0).unwrap();
    worksheet.set_cell_style(2, 2, 6).unwrap();
    worksheet.cols = vec![
        Col {
            style: Some(3),
            ..column(1, 5, 20.0)
        },
        Col {
            custom_width: false,
            hidden: true,
            style: Some(4),
            ..column(7, 7, default_width)
        },
        Col {
            custom_width: false,
            style: Some(5),
            ..column(8, 8, default_width)
        },
    ];
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    assert_eq!(
        worksheet.column_styles(1, 9).unwrap(),
        [3, 3, 3, 3, 3, 0, 4, 5, 0]
    );
    for (first, last) in [(0, 1), (2, 1), (1, crate::constants::LAST_COLUMN + 1)] {
        assert!(worksheet.column_styles(first, last).is_err());
    }
    let before = columns_of(&model);

    model.clear_column_styles(0, 2, 8).unwrap();
    assert_eq!(
        columns_of(&model),
        [
            Col {
                style: Some(3),
                ..column(1, 1, 20.0)
            },
            column(2, 5, 20.0),
            Col {
                custom_width: false,
                hidden: true,
                ..column(7, 7, default_width)
            },
        ]
    );
    assert_eq!(model.get_model().get_cell_style_index(0, 2, 2).unwrap(), 6);
    assert_eq!(model.get_model().get_cell_style_index(0, 3, 3).unwrap(), 0);
    model.undo().unwrap();
    assert_eq!(columns_of(&model), before);
    model.redo().unwrap();
    assert_eq!(columns_of(&model)[1], column(2, 5, 20.0));
}

#[test]
fn clearing_row_styles_changes_only_each_rows_first_entry_and_undoes_exactly() {
    let mut model = new_empty_user_model();
    let styled = |r: i32, s: i32| Row {
        custom_format: true,
        s,
        ..row(r, 30.0, false)
    };
    model.model.workbook.worksheet_mut(0).unwrap().rows = vec![
        Row {
            hidden: true,
            ..styled(3, 5)
        },
        styled(3, 6),
        styled(4, 0),
        row(6, 30.0, false),
    ];
    let before = rows_of(&model);

    model.clear_row_styles(0, &[6, 3, 4, 3, 5]).unwrap();
    assert_eq!(
        rows_of(&model),
        [
            row(3, 30.0, true),
            styled(3, 6),
            row(4, 30.0, false),
            row(6, 30.0, false)
        ]
    );
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
    model.redo().unwrap();
    assert_eq!(rows_of(&model)[0], row(3, 30.0, true));
}

#[test]
fn a_fit_never_changes_a_custom_or_hidden_row_and_keeps_the_style_of_the_others() {
    let mut model = new_empty_user_model();
    let styled = Row {
        r: 3,
        height: 12.0,
        has_height: true,
        custom_format: true,
        custom_height: false,
        s: 1,
        hidden: false,
    };
    let hidden = Row {
        r: 2,
        height: 12.0,
        has_height: true,
        custom_format: false,
        custom_height: false,
        s: 0,
        hidden: true,
    };
    model.model.workbook.worksheet_mut(0).unwrap().rows =
        vec![row(1, 10.0, false), hidden.clone(), styled.clone()];
    let before = rows_of(&model);

    model
        .fit_row_heights(0, &[(1, 62.5), (2, 62.5), (3, 62.5), (4, 62.5)])
        .unwrap();
    let after = rows_of(&model);
    assert_eq!(after.len(), 4);
    assert_eq!(after[..2], before[..2]);
    assert_eq!(
        after[2],
        Row {
            height: 62.5 / 1.5625,
            ..styled
        }
    );
    assert_eq!(
        after[3],
        Row {
            r: 4,
            height: 62.5 / 1.5625,
            has_height: true,
            custom_format: false,
            custom_height: false,
            s: 0,
            hidden: false,
        }
    );

    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
    model.redo().unwrap();
    assert_eq!(rows_of(&model), after);
}

#[test]
fn entering_several_lines_grows_the_row_without_marking_it_set_by_hand() {
    let mut model = new_empty_user_model();
    let before = rows_of(&model);
    model.set_user_input(0, 1, 1, "uno\ndos\ntres").unwrap();
    let grown = rows_of(&model);
    assert!(model.get_row_height(0, 1).unwrap() > 25.0);
    assert!(!grown[0].custom_height);

    model.set_rows_height(0, 2, 2, 25.0).unwrap();
    let sized = rows_of(&model);
    model.set_user_input(0, 2, 1, "uno\ndos\ntres").unwrap();
    assert_eq!(rows_of(&model), sized);

    model.undo().unwrap();
    assert_eq!(rows_of(&model), sized);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), grown);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), before);
    model.redo().unwrap();
    assert_eq!(rows_of(&model), grown);
}

#[test]
fn a_write_into_a_hidden_row_leaves_its_entry_as_it_was() {
    let mut model = new_empty_user_model();
    let hidden = vec![without_height(2, true), row(4, 30.0, true)];
    model.model.workbook.worksheet_mut(0).unwrap().rows = hidden.clone();
    for row in [2, 4] {
        model.set_user_input(0, row, 1, "uno\ndos\ntres").unwrap();
        assert_eq!(rows_of(&model), hidden);
        model.undo().unwrap();
        assert_eq!(rows_of(&model), hidden);
    }
}
