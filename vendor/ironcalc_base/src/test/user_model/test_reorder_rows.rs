#![allow(clippy::unwrap_used)]

use crate::expressions::types::Area;
use crate::test::user_model::test_cached_arrays::cells;
use crate::{Model, UserModel};

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

// `rows` typed from A1 on, with an empty history.
fn table(rows: &[&[&str]]) -> UserModel<'static> {
    let mut model = Model::new_empty("reorder", "en", "UTC", "en").unwrap();
    for (row, values) in (1..).zip(rows) {
        for (column, value) in (1..).zip(values.iter()) {
            if !value.is_empty() {
                model
                    .set_user_input(0, row, column, value.to_string())
                    .unwrap();
            }
        }
    }
    model.evaluate();
    UserModel::from_model(model)
}

fn column(model: &UserModel, column: i32, rows: i32) -> Vec<String> {
    (1..=rows)
        .map(|row| model.get_cell_content(0, row, column).unwrap())
        .collect()
}

fn shown(model: &UserModel, column: i32, rows: i32) -> Vec<String> {
    (1..=rows)
        .map(|row| model.get_formatted_cell_value(0, row, column).unwrap())
        .collect()
}

#[test]
fn values_formats_and_formulas_move_with_their_row_in_one_undo_step() {
    let mut model = table(&[&["c", "=A1&1"], &["a", "=A2&2"], &["b", "=A3&3"]]);
    model
        .update_range_style(&area(1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(2, 2, 1, 1), "num_fmt", "0.00")
        .unwrap();
    let before = cells(&model);
    model
        .reorder_rows(&area(1, 1, 2, 3), &[(2, 1), (3, 2), (1, 3)])
        .unwrap();
    assert_eq!(column(&model, 1, 3), ["a", "b", "c"]);
    assert_eq!(column(&model, 2, 3), ["=A1&2", "=A2&3", "=A3&1"]);
    assert_eq!(shown(&model, 2, 3), ["a2", "b3", "c1"]);
    assert!(model.get_cell_style(0, 3, 1).unwrap().font.b);
    assert!(!model.get_cell_style(0, 1, 1).unwrap().font.b);
    assert_eq!(model.get_cell_style(0, 1, 2).unwrap().num_fmt, "0.00");
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn rows_left_out_of_the_moves_stay_put() {
    let mut model = table(&[&["c"], &["hidden"], &["a"]]);
    model
        .reorder_rows(&area(1, 1, 1, 3), &[(3, 1), (1, 3)])
        .unwrap();
    assert_eq!(column(&model, 1, 3), ["a", "hidden", "c"]);
}

#[test]
fn the_blank_cells_a_reorder_writes_are_told_before_it() {
    let mut model = table(&[&["c"], &["a", "1"], &["b"]]);
    model
        .update_range_style(&area(1, 1, 16_384, 1), "font.b", "true")
        .unwrap();
    let before = cells(&model).len();
    let whole = area(1, 1, 5, 3);
    for (moves, told) in [(vec![(2, 3), (3, 2)], 0), (vec![(1, 3), (3, 1)], 4 + 3)] {
        assert_eq!(model.cells_reordering_restyles(&whole, &moves), Ok(told));
        model.reorder_rows(&whole, &moves).unwrap();
        assert_eq!(cells(&model).len() - before, told as usize);
    }
    let outside = area(1, 16_384, 2, 3);
    assert!(model.cells_reordering_restyles(&outside, &[]).is_err());
}

#[test]
fn moves_that_change_nothing_add_no_undo_step() {
    let mut model = table(&[&["a"], &["b"]]);
    model
        .reorder_rows(&area(1, 1, 1, 2), &[(1, 1), (2, 2)])
        .unwrap();
    assert!(!model.can_undo());
}

#[test]
fn moves_that_are_not_a_permutation_inside_the_area_are_refused() {
    let mut model = table(&[&["a"], &["b"], &["c"]]);
    let before = cells(&model);
    for moves in [
        vec![(1, 2), (2, 2)],
        vec![(1, 2), (2, 3)],
        vec![(1, 4), (4, 1)],
    ] {
        assert!(model.reorder_rows(&area(1, 1, 1, 3), &moves).is_err());
    }
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());
}

#[test]
fn a_dynamic_array_anchored_in_a_moved_row_spills_again_where_it_lands() {
    let mut model = table(&[&["c", "=SEQUENCE(2)"], &["b"], &["a"]]);
    assert_eq!(shown(&model, 2, 4), ["1", "2", "", ""]);
    let before = cells(&model);
    model
        .reorder_rows(&area(1, 1, 2, 3), &[(3, 1), (1, 3)])
        .unwrap();
    assert_eq!(column(&model, 1, 3), ["a", "b", "c"]);
    assert_eq!(shown(&model, 2, 4), ["", "", "1", "2"]);
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn a_spill_reaching_in_from_a_row_that_stays_is_refused() {
    let mut model = table(&[&["c", "=SEQUENCE(3)"], &["b"], &["a"]]);
    let before = cells(&model);
    assert!(model
        .reorder_rows(&area(1, 1, 2, 3), &[(3, 2), (2, 3)])
        .is_err());
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());
}

#[test]
fn an_array_of_more_than_one_cell_that_does_not_spill_is_refused() {
    let mut model = table(&[&["c"], &["b"], &["a"]]);
    model
        .set_user_array_formula(0, 1, 2, 1, 2, "=A1:A2")
        .unwrap();
    let before = cells(&model);
    assert!(model
        .reorder_rows(&area(1, 1, 2, 3), &[(3, 1), (1, 3)])
        .is_err());
    assert_eq!(cells(&model), before);
}

fn grid(model: &UserModel, rows: i32, columns: i32) -> Vec<String> {
    (1..=rows)
        .flat_map(|row| {
            (1..=columns).map(move |column| model.get_formatted_cell_value(0, row, column).unwrap())
        })
        .collect()
}

fn fully_evaluated(model: &UserModel) -> UserModel<'static> {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    fresh
}

#[test]
fn a_formula_reading_a_spill_past_the_moved_columns_follows_it() {
    let mut model = table(&[
        &["c", "=SEQUENCE(1,3)"],
        &["b"],
        &["a"],
        &[],
        &["", "", "", "", "", "=D1*10+D3"],
    ]);
    assert_eq!(model.get_formatted_cell_value(0, 5, 6).unwrap(), "30");
    model
        .reorder_rows(&area(1, 1, 2, 3), &[(3, 1), (1, 3)])
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 5, 6).unwrap(), "3");
    assert_eq!(grid(&model, 5, 6), grid(&fully_evaluated(&model), 5, 6));
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 5, 6).unwrap(), "30");
    assert_eq!(grid(&model, 5, 6), grid(&fully_evaluated(&model), 5, 6));
    model.redo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 5, 6).unwrap(), "3");
    assert_eq!(grid(&model, 5, 6), grid(&fully_evaluated(&model), 5, 6));
}

// As measured in Excel, which does not do so in a copy.
#[test]
fn a_moved_range_keeps_its_part_on_the_sheet_and_a_named_sheet_its_cells() {
    for (formula, moved) in [
        ("=SUM(C1:C2)", "=SUM(C1:C1)"),
        ("=SUM(C1:C$5)", "=SUM(C1:C$5)"),
        ("=SUM(C$5:C1)", "=SUM(C1:C$5)"),
        ("=SUM(C1:D1)", "=SUM(#REF!)"),
        ("=C1", "=#REF!"),
        ("=C2+Sheet1!C2", "=C1+Sheet1!C2"),
        ("=SUM(Sheet1!C1:C2)", "=SUM(Sheet1!C1:C2)"),
    ] {
        let mut model = table(&[&["b"], &["a", formula]]);
        let typed = model.get_cell_content(0, 2, 2).unwrap();
        model
            .reorder_rows(&area(1, 1, 2, 2), &[(2, 1), (1, 2)])
            .unwrap();
        assert_eq!(column(&model, 2, 2), [moved, ""], "{formula}");
        model.undo().unwrap();
        assert_eq!(column(&model, 2, 2), ["", typed.as_str()]);
        model.redo().unwrap();
        assert_eq!(column(&model, 2, 2), [moved, ""], "{formula}");
    }
}
