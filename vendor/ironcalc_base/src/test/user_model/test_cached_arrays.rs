#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use crate::constants::LAST_COLUMN;
use crate::expressions::types::Area;
use crate::types::{ArrayKind, Cell, FormulaValue, SpillValue};
use crate::{Model, UserModel};

// A cached dynamic array two columns wide and nine rows tall, anchored at C3.
const SPILL: (i32, i32) = (3, 3);
// A cached two by two CSE array, anchored at F3.
const CSE: (i32, i32) = (3, 6);
const CSE_TEXTS: [&str; 4] = ["top", "b", "c", "d"];

fn spill_value(row: i32, column: i32) -> f64 {
    f64::from(row * 100 + column)
}

// The arrays as a file saved with the add-in gives them: an anchor with the formula, its
// range and its value, and the other cells holding their values.
pub(crate) fn cached_arrays() -> UserModel<'static> {
    let mut seed = Model::new_empty("arrays", "en", "UTC", "en").unwrap();
    seed.set_user_input(0, 1, 1, "7".to_string()).unwrap();
    seed.set_user_input(0, SPILL.0, SPILL.1, "=BDH(A1,\"PX_LAST\")".to_string())
        .unwrap();
    seed.set_user_input(0, CSE.0, CSE.1, "=BDS(A1,\"TOP\")".to_string())
        .unwrap();
    seed.set_user_input(0, 1, 10, "=SUM(C3:D11)".to_string())
        .unwrap();
    seed.set_user_input(0, 1, 8, "=BDP(A1)".to_string())
        .unwrap();
    let mut book = seed.workbook;
    let data = &mut book.worksheets[0].sheet_data;
    let single_formula = data.get(1, 8).unwrap().get_formula().unwrap();
    data.insert(
        1,
        8,
        Cell::CellFormula {
            f: single_formula,
            s: 0,
            v: FormulaValue::Number(9.0),
        },
    );
    let spill_formula = data.get(SPILL.0, SPILL.1).unwrap().get_formula().unwrap();
    let cse_formula = data.get(CSE.0, CSE.1).unwrap().get_formula().unwrap();
    data.insert(
        SPILL.0,
        SPILL.1,
        Cell::new_array_formula(
            spill_formula,
            0,
            (2, 9),
            ArrayKind::Dynamic,
            FormulaValue::Number(spill_value(SPILL.0, SPILL.1)),
        ),
    );
    for row in SPILL.0..SPILL.0 + 9 {
        for column in SPILL.1..SPILL.1 + 2 {
            if (row, column) != SPILL {
                let value = SpillValue::Number(spill_value(row, column));
                data.insert(row, column, Cell::new_spill_cell(0, SPILL, value));
            }
        }
    }
    data.insert(
        CSE.0,
        CSE.1,
        Cell::new_array_formula(
            cse_formula,
            0,
            (2, 2),
            ArrayKind::Cse,
            FormulaValue::Text(CSE_TEXTS[0].to_string()),
        ),
    );
    for (index, (row, column)) in [(3, 7), (4, 6), (4, 7)].into_iter().enumerate() {
        let value = SpillValue::Text(CSE_TEXTS[index + 1].to_string());
        data.insert(row, column, Cell::new_spill_cell(0, CSE, value));
    }
    let mut model = Model::from_workbook(book, "en").unwrap();
    model.evaluate_opened().unwrap();
    UserModel::from_model(model)
}

pub(crate) fn cells(model: &UserModel) -> BTreeMap<(i32, i32), Cell> {
    model.get_model().workbook.worksheets[0]
        .sheet_data
        .iter()
        .map(|(row, column, cell)| ((row, column), cell.clone()))
        .collect()
}

fn spill_total() -> f64 {
    (SPILL.0..SPILL.0 + 9)
        .flat_map(|row| (SPILL.1..SPILL.1 + 2).map(move |column| spill_value(row, column)))
        .sum()
}

fn assert_anchor(model: &UserModel, at: (i32, i32), range: (i32, i32), kind: ArrayKind) {
    match model.get_model().workbook.worksheets[0]
        .sheet_data
        .get(at.0, at.1)
    {
        Some(Cell::ArrayFormula(array)) => {
            assert_eq!(array.r, range);
            assert_eq!(array.kind, kind);
            assert!(array.v.is_cached());
        }
        other => panic!("no cached anchor at {at:?}: {other:?}"),
    }
}

// Both arrays whole at `spill` and `cse`, every cell with its kept value and pointing at its
// anchor, and the anchors' formulas reading `reference`.
pub(crate) fn assert_arrays_at(
    model: &UserModel,
    spill: (i32, i32),
    cse: (i32, i32),
    reference: &str,
) {
    let data = &model.get_model().workbook.worksheets[0].sheet_data;
    assert_anchor(model, spill, (2, 9), ArrayKind::Dynamic);
    assert_anchor(model, cse, (2, 2), ArrayKind::Cse);
    for row in 0..9 {
        for column in 0..2 {
            let at = (spill.0 + row, spill.1 + column);
            let kept = spill_value(SPILL.0 + row, SPILL.1 + column);
            assert_eq!(
                model.get_formatted_cell_value(0, at.0, at.1).unwrap(),
                kept.to_string()
            );
            if (row, column) != (0, 0) {
                assert_eq!(
                    data.get(at.0, at.1).and_then(Cell::spill_anchor),
                    Some(spill)
                );
            }
        }
    }
    for (index, (row, column)) in [(0, 0), (0, 1), (1, 0), (1, 1)].into_iter().enumerate() {
        let at = (cse.0 + row, cse.1 + column);
        assert_eq!(
            model.get_formatted_cell_value(0, at.0, at.1).unwrap(),
            CSE_TEXTS[index]
        );
        if index > 0 {
            assert_eq!(data.get(at.0, at.1).and_then(Cell::spill_anchor), Some(cse));
        }
    }
    assert_eq!(
        model.get_cell_content(0, spill.0, spill.1).unwrap(),
        format!("=BDH({reference},\"PX_LAST\")")
    );
    assert_eq!(
        model.get_cell_content(0, cse.0, cse.1).unwrap(),
        format!("=BDS({reference},\"TOP\")")
    );
}

// The step moves both arrays whole; undo puts every cell back as it was and redo moves them
// again. `total_at` is where the SUM over the spill lands, when its range moves with it.
fn assert_moves_whole(
    step: impl Fn(&mut UserModel) -> Result<(), String>,
    spill: (i32, i32),
    cse: (i32, i32),
    reference: &str,
    total_at: Option<(i32, i32)>,
) {
    let mut model = cached_arrays();
    assert_arrays_at(&model, SPILL, CSE, "A1");
    let before = cells(&model);

    step(&mut model).unwrap();
    assert_arrays_at(&model, spill, cse, reference);
    if let Some((row, column)) = total_at {
        assert_eq!(
            model.get_formatted_cell_value(0, row, column).unwrap(),
            spill_total().to_string()
        );
    }
    let after = cells(&model);

    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    assert_arrays_at(&model, SPILL, CSE, "A1");

    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn inserting_a_row_above_moves_cached_arrays_whole() {
    assert_moves_whole(
        |m| m.insert_rows(0, 1, 1),
        (4, 3),
        (4, 6),
        "A2",
        Some((2, 10)),
    );
}

#[test]
fn inserting_a_column_to_the_left_moves_cached_arrays_whole() {
    assert_moves_whole(
        |m| m.insert_columns(0, 1, 1),
        (3, 4),
        (3, 7),
        "B1",
        Some((1, 11)),
    );
}

#[test]
fn moving_a_column_over_cached_arrays_moves_them_whole() {
    // Column B goes past both arrays to H: they shift one column left.
    assert_moves_whole(
        |m| m.move_columns_action(0, 2, 1, 6),
        (3, 2),
        (3, 5),
        "A1",
        None,
    );
}

#[test]
fn deleting_a_row_above_moves_cached_arrays_whole() {
    assert_moves_whole(
        |m| m.delete_rows(0, 2, 1),
        (2, 3),
        (2, 6),
        "A1",
        Some((1, 10)),
    );
}

#[test]
fn moving_rows_over_cached_arrays_moves_them_whole() {
    // Row 2 goes below both arrays: they shift one row up.
    assert_moves_whole(
        |m| m.move_rows_action(0, 2, 1, 10),
        (2, 3),
        (2, 6),
        "A1",
        None,
    );
}

#[test]
fn kept_cells_put_back_a_cached_array_that_was_cleared() {
    let mut model = cached_arrays();
    let before = cells(&model);
    for (at, (width, height), formula) in [
        (SPILL, (2, 9), "=BDH(A1,\"PX_LAST\")"),
        (CSE, (2, 2), "=BDS(A1,\"TOP\")"),
    ] {
        let area = Area {
            sheet: 0,
            row: at.0,
            column: at.1,
            width,
            height,
        };
        let kept = (at.0..at.0 + height)
            .flat_map(|row| (at.1..at.1 + width).map(move |column| (row, column)))
            .map(|(row, column)| {
                let formula = ((row, column) == at).then(|| formula.to_string());
                (row, column, formula, before[&(row, column)].clone())
            })
            .collect();
        model.range_clear_contents(&area).unwrap();
        let cleared = cells(&model);
        model.set_kept_cells(0, kept).unwrap();
        assert_eq!(cells(&model), before);
        assert_arrays_at(&model, SPILL, CSE, "A1");
        model.undo().unwrap();
        assert_eq!(cells(&model), cleared);
        model.redo().unwrap();
        assert_eq!(cells(&model), before);
    }
}

#[test]
fn a_step_that_would_split_a_cached_array_is_refused() {
    let mut model = cached_arrays();
    let before = cells(&model);
    // Through the spill, which cannot be computed again.
    assert!(model.insert_rows(0, 5, 1).is_err());
    assert!(model.insert_columns(0, 4, 1).is_err());
    assert!(model.delete_rows(0, 11, 1).is_err());
    assert!(model.delete_columns(0, 4, 1).is_err());
    assert!(model.move_columns_action(0, 4, 1, 1).is_err());
    assert!(model.move_rows_action(0, 5, 1, 10).is_err());
    // Through the CSE array, as before.
    assert!(model.insert_columns(0, 7, 1).is_err());
    assert_eq!(cells(&model), before);
}

#[test]
fn deleting_the_rows_or_columns_of_cached_arrays_drops_them_and_undo_brings_them_back() {
    let mut model = cached_arrays();
    let before = cells(&model);
    model.delete_rows(0, 3, 9).unwrap();
    let data = &model.get_model().workbook.worksheets[0].sheet_data;
    assert!((3..12).all(|row| (3..8).all(|column| data.get(row, column).is_none())));
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    assert_arrays_at(&model, SPILL, CSE, "A1");

    model.delete_columns(0, SPILL.1, 5).unwrap();
    let data = &model.get_model().workbook.worksheets[0].sheet_data;
    assert!((3..12).all(|row| (3..8).all(|column| data.get(row, column).is_none())));
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    assert_arrays_at(&model, SPILL, CSE, "A1");
}

fn one_cell(row: i32, column: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width: 1,
        height: 1,
    }
}

#[test]
fn a_cell_of_a_cached_array_other_than_its_anchor_cannot_be_changed() {
    let mut model = cached_arrays();
    let before = cells(&model);
    // As Excel: "You can't change part of an array."
    for (row, column) in [(3, 4), (5, 3), (11, 4), (3, 7), (4, 6)] {
        assert!(model.set_user_input(0, row, column, "1").is_err());
        assert!(model.range_clear_contents(&one_cell(row, column)).is_err());
        assert!(model.range_clear_all(&one_cell(row, column)).is_err());
    }
    // A CSE array is entered and changed whole, so its anchor alone is refused too.
    assert!(model.set_user_input(0, CSE.0, CSE.1, "1").is_err());
    assert_eq!(cells(&model), before);
}

// The edit at the spill's anchor replaces the whole array; undo brings back the anchor with
// its cached value and every cell of the array, and redo replaces it again.
fn assert_anchor_edit_replaces_the_array(edit: impl Fn(&mut UserModel) -> Result<(), String>) {
    let mut model = cached_arrays();
    let before = cells(&model);

    edit(&mut model).unwrap();
    let data = &model.get_model().workbook.worksheets[0].sheet_data;
    for row in SPILL.0..SPILL.0 + 9 {
        for column in SPILL.1..SPILL.1 + 2 {
            if (row, column) != SPILL {
                assert!(data.get(row, column).is_none(), "{row},{column}");
            }
        }
    }
    let after = cells(&model);

    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    assert_arrays_at(&model, SPILL, CSE, "A1");
    assert_eq!(
        model.get_formatted_cell_value(0, 1, 10).unwrap(),
        spill_total().to_string()
    );

    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn typing_over_the_anchor_of_a_cached_spill_replaces_the_whole_array() {
    assert_anchor_edit_replaces_the_array(|m| m.set_user_input(0, SPILL.0, SPILL.1, "5"));
    let mut model = cached_arrays();
    model.set_user_input(0, SPILL.0, SPILL.1, "5").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 10).unwrap(), "5");
}

#[test]
fn clearing_the_anchor_of_a_cached_spill_clears_the_whole_array() {
    assert_anchor_edit_replaces_the_array(|m| m.range_clear_contents(&one_cell(SPILL.0, SPILL.1)));
    assert_anchor_edit_replaces_the_array(|m| m.range_clear_all(&one_cell(SPILL.0, SPILL.1)));
    assert_anchor_edit_replaces_the_array(|m| {
        let bounds = one_cell(SPILL.0, SPILL.1);
        m.range_clear_contents_of_areas(&bounds, std::slice::from_ref(&bounds))
    });
}

#[test]
fn clearing_a_whole_cached_cse_array_is_undone_exactly() {
    let mut model = cached_arrays();
    let before = cells(&model);
    let area = Area {
        sheet: 0,
        row: CSE.0,
        column: CSE.1,
        width: 2,
        height: 2,
    };
    model.range_clear_contents(&area).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, CSE.0, CSE.1).unwrap(), "");
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    assert_arrays_at(&model, SPILL, CSE, "A1");
}

fn cut_and_paste(
    model: &mut UserModel,
    source: (i32, i32, i32, i32),
    at: (i32, i32),
) -> Result<(), String> {
    model.set_selected_cell(source.0, source.1)?;
    model.set_selected_range(source.0, source.1, source.2, source.3)?;
    let cut = model.copy_to_clipboard()?;
    model.set_selected_cell(at.0, at.1)?;
    model.paste_from_clipboard(0, source, &cut.data, true)
}

#[test]
fn cutting_and_pasting_moves_cached_arrays_as_they_are() {
    let mut model = cached_arrays();
    let before = cells(&model);

    cut_and_paste(&mut model, (3, 3, 11, 7), (20, 3)).unwrap();
    assert_arrays_at(&model, (20, 3), (20, 6), "A1");
    for row in 3..12 {
        for column in 3..8 {
            assert_eq!(model.get_formatted_cell_value(0, row, column).unwrap(), "");
        }
    }
    let after = cells(&model);

    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn undo_gives_back_all_of_a_cached_spill_a_cut_row_landed_on() {
    // One column wide, so the row it is anchored in holds no other cell of it.
    let mut book = cached_arrays().get_model().workbook.clone();
    let data = &mut book.worksheets[0].sheet_data;
    let Some(Cell::ArrayFormula(array)) = data.get_mut(SPILL.0, SPILL.1) else {
        panic!("the anchor of the spill is gone");
    };
    array.r = (1, 9);
    for row in SPILL.0..SPILL.0 + 9 {
        data.remove(row, SPILL.1 + 1);
    }
    let mut model = UserModel::from_model(Model::from_workbook(book, "en").unwrap());
    let cse = Area {
        sheet: 0,
        row: CSE.0,
        column: CSE.1,
        width: 2,
        height: 2,
    };
    model.range_clear_all(&cse).unwrap();
    model.set_user_input(0, 15, 1, "5").unwrap();
    let before = cells(&model);

    cut_and_paste(&mut model, (15, 1, 15, LAST_COLUMN), (SPILL.0, 1)).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), "5");
    for row in SPILL.0..SPILL.0 + 9 {
        assert_eq!(model.get_formatted_cell_value(0, row, 3).unwrap(), "");
    }
    let after = cells(&model);

    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn cutting_and_pasting_a_cached_cell_keeps_its_value_and_copying_it_evaluates_it() {
    let mut model = cached_arrays();
    let before = cells(&model);

    cut_and_paste(&mut model, (1, 8, 1, 8), (2, 8)).unwrap();
    let data = &model.get_model().workbook.worksheets[0].sheet_data;
    assert!(data.get(2, 8).is_some_and(Cell::is_cached_value));
    assert_eq!(model.get_formatted_cell_value(0, 2, 8).unwrap(), "9");
    assert_eq!(model.get_cell_content(0, 2, 8).unwrap(), "=BDP(A1)");
    assert_eq!(model.get_formatted_cell_value(0, 1, 8).unwrap(), "");
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);

    // A copy is a new formula, evaluated as Excel does without the add-in.
    model.set_selected_cell(2, 8).unwrap();
    let copy = model.copy_to_clipboard().unwrap();
    model.set_selected_cell(5, 9).unwrap();
    model
        .paste_from_clipboard(0, (2, 8, 2, 8), &copy.data, false)
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 5, 9).unwrap(), "#NAME?");
    assert_eq!(model.get_formatted_cell_value(0, 2, 8).unwrap(), "9");
}

#[test]
fn a_cached_cell_whose_formula_passes_the_length_limit_when_cut_is_refused() {
    let mut book = cached_arrays().get_model().workbook.clone();
    let formula = format!(
        "BDP(\"{}\",R[0]C[-7])",
        "x".repeat(8_192 - "=BDP(\"\",A1)".len())
    );
    let cell = book.worksheets[0].sheet_data.get(1, 8).unwrap();
    let index = cell.get_formula().unwrap() as usize;
    book.worksheets[0].shared_formulas[index] = formula;
    let mut model = UserModel::from_model(Model::from_workbook(book, "en").unwrap());
    model.new_sheet().unwrap();
    assert_eq!(model.get_cell_content(0, 1, 8).unwrap().len(), 8_192);
    let before = cells(&model);

    model.set_selected_sheet(0).unwrap();
    model.set_selected_cell(1, 8).unwrap();
    let cut = model.copy_to_clipboard().unwrap();
    model.set_selected_sheet(1).unwrap();
    model.set_selected_cell(1, 8).unwrap();
    let refused = model.paste_from_clipboard(0, (1, 8, 1, 8), &cut.data, true);
    assert!(refused.unwrap_err().contains("8192"));
    assert_eq!(cells(&model), before);
}

#[test]
fn a_cut_that_splits_a_cached_array_is_refused() {
    let mut model = cached_arrays();
    let before = cells(&model);
    // Part of the spill, and the anchor without its spill.
    assert!(cut_and_paste(&mut model, (5, 3, 6, 4), (20, 3)).is_err());
    assert!(cut_and_paste(&mut model, (3, 3, 11, 3), (20, 3)).is_err());
    assert_eq!(cells(&model), before);
}

#[test]
fn a_cut_moves_cached_arrays_onto_part_of_themselves() {
    let mut model = cached_arrays();
    let before = cells(&model);

    cut_and_paste(&mut model, (3, 3, 11, 7), (4, 4)).unwrap();
    assert_arrays_at(&model, (4, 4), (4, 7), "A1");
    let after = cells(&model);

    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}
