#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use crate::expressions::types::Area;
use crate::test::user_model::test_cached_arrays::cells;
use crate::types::{ArrayKind, Cell, FormulaValue};
use crate::{Model, Recalculation, RemoveDuplicatesError, RemovedRows, UserModel, LAST_COLUMN};

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

fn whole_rows(row: i32, height: i32) -> Area {
    area(row, 1, LAST_COLUMN, height)
}

// `rows` typed from A1 on, with an empty history.
fn table(rows: &[&[&str]]) -> UserModel<'static> {
    let mut model = Model::new_empty("dedupe", "en", "UTC", "en").unwrap();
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

fn removed(removed: u32, remaining: u32, hidden_removed: u32) -> RemovedRows {
    RemovedRows {
        removed,
        remaining,
        hidden_removed,
    }
}

fn dedupe(model: &mut UserModel, area: &Area, keys: &[i32]) -> RemovedRows {
    model.remove_duplicate_rows(area, 0, keys).unwrap()
}

#[test]
fn text_matches_ignoring_case_and_the_first_row_is_kept() {
    let mut model = table(&[&["Ana", "1"], &["ana", "2"], &["ANA", "3"], &["Bo", "4"]]);
    let result = dedupe(&mut model, &area(1, 1, 2, 4), &[1]);
    assert_eq!(result, removed(2, 2, 0));
    assert_eq!(column(&model, 1, 4), ["Ana", "Bo", "", ""]);
    assert_eq!(column(&model, 2, 4), ["1", "4", "", ""]);
}

#[test]
fn a_trailing_space_makes_text_differ() {
    let mut model = table(&[&["Ana"], &["Ana "], &["Ana"]]);
    let result = dedupe(&mut model, &area(1, 1, 1, 3), &[1]);
    assert_eq!(result, removed(1, 2, 0));
    assert_eq!(column(&model, 1, 3), ["Ana", "Ana ", ""]);
}

#[test]
fn a_number_and_the_text_it_shows_match_as_in_excel() {
    let mut model = table(&[&["1"], &["'1"], &["TRUE"], &["'TRUE"], &["'true"]]);
    let result = dedupe(&mut model, &area(1, 1, 1, 5), &[1]);
    assert_eq!(result, removed(3, 2, 0));
    assert_eq!(column(&model, 1, 5), ["1", "TRUE", "", "", ""]);
}

#[test]
fn a_blank_cell_and_a_formula_showing_nothing_match() {
    let mut model = table(&[&["", "a"], &["=\"\"", "b"], &["", "c"], &["x", "d"]]);
    let result = dedupe(&mut model, &area(1, 1, 2, 4), &[1]);
    assert_eq!(result, removed(2, 2, 0));
    assert_eq!(column(&model, 2, 4), ["a", "d", "", ""]);
}

#[test]
fn errors_match_by_their_code() {
    let mut model = table(&[&["=NA()"], &["=1/0"], &["=NA()"], &["#N/A"]]);
    let result = dedupe(&mut model, &area(1, 1, 1, 4), &[1]);
    assert_eq!(result, removed(2, 2, 0));
    assert_eq!(shown(&model, 1, 4), ["#N/A", "#DIV/0!", "", ""]);
}

#[test]
fn numbers_compare_by_the_value_they_show() {
    let mut model = table(&[&["0.123"], &["0.124"], &["2024-03-02"], &["2024-03-02"]]);
    model
        .update_range_style(&area(1, 1, 1, 2), "num_fmt", "0.00")
        .unwrap();
    model
        .update_range_style(&area(4, 1, 1, 1), "num_fmt", "d/m/yyyy")
        .unwrap();
    let result = dedupe(&mut model, &area(1, 1, 1, 4), &[1]);
    assert_eq!(result, removed(1, 3, 0));
    assert_eq!(shown(&model, 1, 4), ["0.12", "2024-03-02", "2/3/2024", ""]);
}

#[test]
fn rows_match_only_when_every_key_column_matches_and_the_others_travel() {
    let mut model = table(&[
        &["a", "x", "1"],
        &["a", "y", "2"],
        &["a", "x", "3"],
        &["b", "x", "4"],
        &["a", "y", "5"],
    ]);
    let result = dedupe(&mut model, &area(1, 1, 3, 5), &[1, 2]);
    assert_eq!(result, removed(2, 3, 0));
    assert_eq!(column(&model, 1, 5), ["a", "a", "b", "", ""]);
    assert_eq!(column(&model, 2, 5), ["x", "y", "x", "", ""]);
    assert_eq!(column(&model, 3, 5), ["1", "2", "4", "", ""]);
}

#[test]
fn header_rows_are_neither_compared_nor_moved() {
    let mut model = table(&[&["a"], &["a"], &["b"], &["a"]]);
    let result = model
        .remove_duplicate_rows(&area(1, 1, 1, 4), 1, &[1])
        .unwrap();
    assert_eq!(result, removed(1, 2, 0));
    assert_eq!(column(&model, 1, 4), ["a", "a", "b", ""]);
}

#[test]
fn a_header_alone_removes_nothing() {
    let mut model = table(&[&["a"], &["a"]]);
    let result = model
        .remove_duplicate_rows(&area(1, 1, 1, 1), 1, &[1])
        .unwrap();
    assert_eq!(result, removed(0, 0, 0));
    assert!(!model.can_undo());
}

#[test]
fn nothing_is_written_and_no_undo_step_added_when_no_row_matches() {
    let mut model = table(&[&["a"], &["b"], &["c"]]);
    let before = cells(&model);
    let result = dedupe(&mut model, &area(1, 1, 1, 3), &[1]);
    assert_eq!(result, removed(0, 3, 0));
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());
}

#[test]
fn cells_outside_the_area_never_move() {
    let mut model = table(&[
        &["L1", "a", "R1"],
        &["L2", "a", "R2"],
        &["L3", "b", "R3"],
        &["L4", "", "R4"],
    ]);
    model.set_user_input(0, 5, 2, "below").unwrap();
    let result = dedupe(&mut model, &area(1, 2, 1, 4), &[2]);
    assert_eq!(result, removed(1, 3, 0));
    assert_eq!(column(&model, 1, 5), ["L1", "L2", "L3", "L4", ""]);
    assert_eq!(column(&model, 2, 5), ["a", "b", "", "", "below"]);
    assert_eq!(column(&model, 3, 5), ["R1", "R2", "R3", "R4", ""]);
}

#[test]
fn formats_move_with_their_row_and_freed_rows_lose_theirs() {
    let mut model = table(&[&["a", "1"], &["a", "2"], &["b", "3"]]);
    model
        .update_range_style(&area(3, 2, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(2, 1, 1, 1), "fill.bg_color", "#FF0000")
        .unwrap();
    dedupe(&mut model, &area(1, 1, 2, 3), &[1]);
    assert!(model.get_cell_style(0, 2, 2).unwrap().font.b);
    assert!(!model.get_cell_style(0, 3, 2).unwrap().font.b);
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    assert!(worksheet.cell(3, 1).is_none());
    assert!(worksheet.cell(3, 2).is_none());
    assert_eq!(
        model.get_cell_style(0, 2, 1).unwrap(),
        model.get_cell_style(0, 9, 9).unwrap()
    );
}

#[test]
fn moved_formulas_are_rewritten_for_their_row_and_outside_references_keep_their_address() {
    let mut model = table(&[
        &["a", "1", "=B1*10"],
        &["a", "2", "=B2*10"],
        &["b", "3", "=B3*10"],
    ]);
    model.set_user_input(0, 1, 5, "=C3").unwrap();
    dedupe(&mut model, &area(1, 1, 3, 3), &[1]);
    assert_eq!(column(&model, 3, 3), ["=B1*10", "=B2*10", ""]);
    assert_eq!(shown(&model, 3, 3), ["10", "30", ""]);
    assert_eq!(model.get_cell_content(0, 1, 5).unwrap(), "=C3");
    assert_eq!(model.get_formatted_cell_value(0, 1, 5).unwrap(), "0");
}

#[test]
fn undo_restores_every_cell_exactly_and_redo_removes_again() {
    let mut model = table(&[
        &["a", "1", "=B1*10"],
        &["A", "2", "=B2*10"],
        &["b", "3", "=SUM(B$1:B3)"],
        &["a", "", "x"],
        &["c", "5", "=C3&\"!\""],
    ]);
    model
        .update_range_style(&area(2, 1, 3, 1), "num_fmt", "0.0")
        .unwrap();
    model
        .update_range_style(&area(4, 3, 1, 1), "font.i", "true")
        .unwrap();
    let before = cells(&model);
    let result = dedupe(&mut model, &area(1, 1, 3, 5), &[1]);
    assert_eq!(result, removed(2, 3, 0));
    let after = cells(&model);
    assert_ne!(after, before);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
}

#[test]
fn a_second_run_removes_nothing() {
    let mut model = table(&[&["a"], &["b"], &["a"], &["b"], &["c"]]);
    assert_eq!(
        dedupe(&mut model, &area(1, 1, 1, 5), &[1]),
        removed(2, 3, 0)
    );
    // The freed rows are blank and match each other, so the second run covers the kept rows.
    assert_eq!(
        dedupe(&mut model, &area(1, 1, 1, 3), &[1]),
        removed(0, 3, 0)
    );
}

#[test]
fn more_key_cells_than_the_budget_are_refused_before_anything_is_read() {
    let mut model = table(&[&["a"], &["a"]]);
    let before = cells(&model);
    let keys: Vec<i32> = (1..=20).collect();
    let refused = model.remove_duplicate_rows(&area(1, 1, 20, 1_000_001), 0, &keys);
    assert_eq!(refused, Err(RemoveDuplicatesError::TooManyCells));
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());
}

// A1=a, A2=a, A3=b and column B empty: B3 moves up to B2 and B3 is freed.
fn styled_rows(styled_row: i32) -> UserModel<'static> {
    let mut model = table(&[&["a"], &["a"], &["b"]]);
    model
        .update_range_style(&whole_rows(styled_row, 1), "fill.color", "#336699")
        .unwrap();
    model
}

#[test]
fn a_moved_slot_keeps_the_style_its_row_gave_it() {
    let mut model = styled_rows(3);
    let row_3 = model.get_cell_style(0, 3, 5).unwrap();
    let before = cells(&model);
    dedupe(&mut model, &area(1, 1, 2, 3), &[1]);
    assert_eq!(model.get_cell_style(0, 2, 2).unwrap(), row_3);
    assert_eq!(
        model.get_cell_style(0, 2, 5).unwrap(),
        model.get_cell_style(0, 9, 9).unwrap()
    );
    assert_eq!(model.get_cell_style(0, 3, 2).unwrap(), row_3);
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn a_slot_moved_into_a_styled_row_keeps_the_style_it_showed() {
    let mut model = styled_rows(2);
    let row_2 = model.get_cell_style(0, 2, 5).unwrap();
    let plain = model.get_cell_style(0, 9, 9).unwrap();
    let before = cells(&model);
    dedupe(&mut model, &area(1, 1, 2, 3), &[1]);
    assert_eq!(model.get_cell_style(0, 2, 2).unwrap(), plain);
    assert_eq!(model.get_cell_style(0, 2, 5).unwrap(), row_2);
    assert_eq!(model.get_cell_style(0, 3, 2).unwrap(), plain);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
}

#[test]
fn too_many_slots_to_restyle_are_refused_before_anything_is_written() {
    let mut seed = Model::new_empty("dedupe", "en", "UTC", "en").unwrap();
    for row in 1..=600 {
        let key = if row == 2 { 1 } else { row };
        seed.set_user_input(0, row, 1, key.to_string()).unwrap();
    }
    seed.evaluate();
    let mut model = UserModel::from_model(seed);
    for row in (1..=600).step_by(2) {
        model
            .update_range_style(&whole_rows(row, 1), "fill.color", "#336699")
            .unwrap();
    }
    let before = cells(&model);
    let refused = model.remove_duplicate_rows(&whole_rows(1, 600), 0, &[1]);
    assert_eq!(refused, Err(RemoveDuplicatesError::TooManyCells));
    assert_eq!(cells(&model), before);
}

#[test]
fn moved_formulas_reuse_their_shared_formula() {
    let mut model = table(&[
        &["a", "=A1&1"],
        &["a", "=A2&1"],
        &["b", "=A3&1"],
        &["c", "=A4&1"],
    ]);
    let shared = |model: &UserModel| {
        model.get_model().workbook.worksheets[0]
            .shared_formulas
            .len()
    };
    let before = shared(&model);
    dedupe(&mut model, &area(1, 1, 2, 4), &[1]);
    assert_eq!(shared(&model), before);
    assert_eq!(column(&model, 2, 4), ["=A1&1", "=A2&1", "=A3&1", ""]);
    assert_eq!(shown(&model, 2, 4), ["a1", "b1", "c1", ""]);
}

#[test]
fn hidden_rows_are_compared_compacted_and_counted() {
    let mut model = table(&[&["a", "1"], &["a", "2"], &["b", "3"], &["a", "4"]]);
    model.set_rows_hidden(0, 2, 2, true).unwrap();
    model.set_rows_hidden(0, 3, 3, true).unwrap();
    let result = dedupe(&mut model, &area(1, 1, 2, 4), &[1]);
    assert_eq!(result, removed(2, 2, 1));
    assert_eq!(column(&model, 2, 4), ["1", "3", "", ""]);
    assert!(model.get_model().is_row_hidden(0, 2).unwrap());
}

#[test]
fn merged_cells_are_refused_and_nothing_changes() {
    let mut model = table(&[&["a", "1"], &["a", "2"], &["b", "3"]]);
    let worksheet = model.model.workbook.worksheet_mut(0).unwrap();
    worksheet.merge_cells.push("D1:E1".to_string());
    worksheet.merge_cells.push("B3:C4".to_string());
    worksheet.merge_cells.push("A2:B2".to_string());
    let before = cells(&model);
    let refused = model.remove_duplicate_rows(&area(1, 1, 2, 3), 0, &[1]);
    assert_eq!(
        refused,
        Err(RemoveDuplicatesError::MergedCells {
            row: 2,
            column: 1,
            width: 2,
            height: 1
        })
    );
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());
}

#[test]
fn an_array_in_the_rows_that_would_move_is_refused_and_nothing_changes() {
    let mut model = table(&[&["a"], &["a"], &["b", "", "=SEQUENCE(2)"], &["c"]]);
    let before = cells(&model);
    let refused = model.remove_duplicate_rows(&area(1, 1, 3, 4), 0, &[1]);
    assert_eq!(
        refused,
        Err(RemoveDuplicatesError::ArrayInRange {
            row: 3,
            column: 3,
            width: 1,
            height: 2
        })
    );
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());
}

#[test]
fn a_spill_reaching_in_from_outside_is_refused() {
    let mut model = table(&[&["", "", "a"], &["", "", "a"], &["", "=SEQUENCE(1,2)"]]);
    let before = cells(&model);
    let refused = model.remove_duplicate_rows(&area(1, 3, 1, 3), 0, &[3]);
    assert_eq!(
        refused,
        Err(RemoveDuplicatesError::ArrayInRange {
            row: 3,
            column: 2,
            width: 2,
            height: 1
        })
    );
    assert_eq!(cells(&model), before);
}

#[test]
fn an_array_above_the_first_removed_row_stays_where_it_is() {
    let mut model = table(&[&["a", "=SEQUENCE(2)"], &["b"], &["b", "x"], &["c", "y"]]);
    let result = dedupe(&mut model, &area(1, 1, 2, 4), &[1]);
    assert_eq!(result, removed(1, 3, 0));
    assert_eq!(shown(&model, 2, 4), ["1", "2", "y", ""]);
}

#[test]
fn single_cell_arrays_move_and_a_spill_they_make_there_goes_on_undo() {
    let mut model = table(&[
        &["a", "", "", "9"],
        &["b", "", "", "2"],
        &["b", "", "", "3"],
        &["c", "", "=SEQUENCE(D4)", "1"],
    ]);
    model
        .set_user_array_formula(0, 1, 2, 1, 1, "=D1*2")
        .unwrap();
    model
        .set_user_array_formula(0, 4, 2, 1, 1, "=D4*2")
        .unwrap();
    let before = cells(&model);
    let result = dedupe(&mut model, &area(1, 1, 3, 4), &[1]);
    assert_eq!(result, removed(1, 3, 0));
    assert_eq!(model.get_cell_content(0, 3, 2).unwrap(), "=D3*2");
    assert_eq!(shown(&model, 2, 4), ["18", "", "6", ""]);
    assert_eq!(model.get_cell_content(0, 3, 3).unwrap(), "=SEQUENCE(D3)");
    assert_eq!(shown(&model, 3, 4), ["", "", "1", "2"]);
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(cells(&model), after);
}

#[test]
fn a_cell_keeping_a_cached_value_moves_as_it_is() {
    let mut seed = Model::new_empty("cached", "en", "UTC", "en").unwrap();
    for (row, key) in [(1, "a"), (2, "a"), (3, "b")] {
        seed.set_user_input(0, row, 1, key.to_string()).unwrap();
    }
    seed.set_user_input(0, 3, 2, "=BDP(A3)".to_string())
        .unwrap();
    let mut book = seed.workbook;
    let data = &mut book.worksheets[0].sheet_data;
    let formula = data.get(3, 2).unwrap().get_formula().unwrap();
    data.insert(
        3,
        2,
        Cell::CellFormula {
            f: formula,
            s: 0,
            v: FormulaValue::Number(9.0),
        },
    );
    let mut opened = Model::from_workbook(book, "en").unwrap();
    opened.evaluate_opened().unwrap();
    let mut model = UserModel::from_model(opened);
    let before = cells(&model);
    dedupe(&mut model, &area(1, 1, 2, 3), &[1]);
    assert_eq!(model.get_cell_content(0, 2, 2).unwrap(), "=BDP(A2)");
    assert_eq!(model.get_formatted_cell_value(0, 2, 2).unwrap(), "9");
    assert!(model
        .get_model()
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(2, 2)
        .is_some_and(Cell::is_cached_value));
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
}

// The value kept is of the cells of the other workbook the formula names, so those stay.
#[test]
fn a_kept_value_moves_with_the_cells_of_another_workbook_it_came_from() {
    let cells_of = |row: i32, linked: i32| {
        [
            format!("=[1]Sheet1!B{linked}"),
            format!("='[1]My Sheet'!A$1+'[1]My Sheet'!A{linked}*A{row}"),
            format!("=SUM([1]Sheet1!A{linked}:B$9,[1]Sheet1!C:C,A{row}:A$5)"),
            format!("=BDP('[1]My Sheet'!A{linked},A{row})"),
        ]
    };
    let opened = || {
        let mut seed = Model::new_empty("linked", "en", "UTC", "en").unwrap();
        for (row, key) in [(1, "a"), (2, "a"), (3, "b")] {
            seed.set_user_input(0, row, 1, key.to_string()).unwrap();
        }
        for (column, formula) in (2..).zip(cells_of(3, 3)) {
            seed.set_user_input(0, 3, column, formula).unwrap();
        }
        let mut book = seed.workbook;
        for column in 2..=5 {
            let cell = book.worksheets[0].sheet_data.get_mut(3, column).unwrap();
            *cell.formula_value_mut().unwrap() = FormulaValue::Number(f64::from(column));
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        // Typed, so it has no value to keep. A removal moves it as any formula, and a sort leaves a
        // reference with the name of a sheet as it is.
        model
            .set_user_input(0, 3, 6, "=[1]Sheet1!B3".to_string())
            .unwrap();
        model.evaluate();
        UserModel::from_model(model)
    };
    let assert_moved = |model: &UserModel, row: i32, typed: i32| {
        for (column, formula) in (2..).zip(cells_of(row, 3)) {
            assert_eq!(model.get_cell_content(0, row, column).unwrap(), formula);
            assert_eq!(
                model.get_formatted_cell_value(0, row, column).unwrap(),
                column.to_string()
            );
        }
        assert_eq!(
            model.get_cell_content(0, row, 6).unwrap(),
            format!("=[1]Sheet1!B{typed}")
        );
    };

    fn removes(model: &mut UserModel) {
        dedupe(model, &area(1, 1, 6, 3), &[1]);
    }
    fn sorts(model: &mut UserModel) {
        model
            .reorder_rows(&area(1, 1, 6, 3), &[(1, 3), (3, 1)])
            .unwrap();
    }
    let commands: [(fn(&mut UserModel), i32, i32); 2] = [(removes, 2, 2), (sorts, 1, 3)];
    for (command, row, typed) in commands {
        let mut model = opened();
        let before = cells(&model);
        command(&mut model);
        assert_moved(&model, row, typed);
        let after = cells(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        assert_moved(&model, 3, 3);
        model.redo().unwrap();
        assert_eq!(cells(&model), after);
        assert_moved(&model, row, typed);
    }
}

#[test]
fn rows_there_without_cells_are_put_back_on_undo() {
    let mut model = table(&[&["a"], &["a"], &[], &["b"]]);
    model
        .model
        .workbook
        .worksheet_mut(0)
        .unwrap()
        .sheet_data
        .insert_row(3, std::iter::empty::<(i32, Cell)>());
    let rows = |model: &UserModel| {
        model.get_model().workbook.worksheets[0]
            .sheet_data
            .rows_sorted()
    };
    let before = rows(&model);
    assert_eq!(before, [1, 2, 3, 4]);
    let result = dedupe(&mut model, &area(1, 1, 1, 4), &[1]);
    assert_eq!(result, removed(1, 3, 0));
    model.undo().unwrap();
    assert_eq!(rows(&model), before);
}

#[test]
fn the_history_with_a_removal_survives_a_dump() {
    let mut model = table(&[&["a", "1"], &["a", "2"], &["b", "=B2"]]);
    let before = cells(&model);
    dedupe(&mut model, &area(1, 1, 2, 3), &[1]);
    let after = cells(&model);
    let bytes = model.to_bytes_with_history().unwrap();
    let mut restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    assert_eq!(cells(&restored), after);
    restored.undo().unwrap();
    assert_eq!(cells(&restored), before);
}

#[test]
fn the_step_reports_the_area_it_rewrites() {
    let mut model = table(&[&["a"], &["b"], &["b"], &["c"]]);
    dedupe(&mut model, &area(1, 1, 1, 4), &[1]);
    let step = model.undo_cells().unwrap();
    let reported = |areas: &[Area]| {
        areas
            .iter()
            .map(|area| (area.row, area.column, area.width, area.height))
            .collect::<Vec<_>>()
    };
    assert_eq!(reported(&step.areas), [(3, 1, 1, 2)]);
    assert_eq!(reported(&step.content), [(3, 1, 1, 2)]);
    assert!(step.sheets.is_empty());
}

#[test]
fn the_rows_to_remove_are_told_without_removing_them() {
    let rows: [&[&str]; 5] = [&["x"], &["x"], &["y"], &["X"], &["y"]];
    let mut model = table(&rows);
    let steps = model.can_undo();
    assert_eq!(
        model.duplicate_rows(&area(1, 1, 1, 5), 0, &[1]),
        Ok(vec![2, 4, 5])
    );
    assert_eq!(
        model.duplicate_rows(&area(1, 1, 1, 5), 1, &[1]),
        Ok(vec![4, 5])
    );
    assert_eq!(model.duplicate_rows(&area(1, 1, 1, 1), 0, &[1]), Ok(vec![]));
    assert_eq!(
        model.duplicate_rows(&area(1, 1, 1, 5), 0, &[2]),
        Err(RemoveDuplicatesError::KeyColumnOutside(2))
    );
    assert_eq!(column(&model, 1, 5), ["x", "x", "y", "X", "y"]);
    assert_eq!(model.can_undo(), steps);
    assert_eq!(
        dedupe(&mut model, &area(1, 1, 1, 5), &[1]),
        removed(3, 2, 0)
    );
}

#[test]
fn bad_arguments_are_refused() {
    let mut model = table(&[&["a"], &["a"]]);
    assert_eq!(
        model.remove_duplicate_rows(&area(1, 1, 1, 2), 0, &[]),
        Err(RemoveDuplicatesError::NoKeyColumns)
    );
    assert_eq!(
        model.remove_duplicate_rows(&area(1, 1, 1, 2), 0, &[2]),
        Err(RemoveDuplicatesError::KeyColumnOutside(2))
    );
    assert!(matches!(
        model.remove_duplicate_rows(&area(1, 1, 1, 2), 3, &[1]),
        Err(RemoveDuplicatesError::Model(_))
    ));
    assert!(matches!(
        model.remove_duplicate_rows(&area(0, 1, 1, 2), 0, &[1]),
        Err(RemoveDuplicatesError::Model(_))
    ));
    assert!(matches!(
        model.remove_duplicate_rows(
            &Area {
                sheet: 5,
                ..area(1, 1, 1, 2)
            },
            0,
            &[1]
        ),
        Err(RemoveDuplicatesError::Model(_))
    ));
    assert!(!model.can_undo());
}

// Rows of a thousand-row table with repeated keys, against a plain quadratic reference.
#[test]
fn a_thousand_rows_match_a_naive_reference() {
    let mut model = Model::new_empty("dedupe", "en", "UTC", "en").unwrap();
    let mut rows = Vec::new();
    for row in 1..=1000 {
        let key = format!("{}", (row * 7919) % 137);
        let other = if row % 3 == 0 { "X" } else { "x" };
        model.set_user_input(0, row, 1, key.clone()).unwrap();
        model.set_user_input(0, row, 2, other.to_string()).unwrap();
        model
            .set_user_input(0, row, 3, format!("=A{row}*2"))
            .unwrap();
        rows.push((key, other.to_lowercase(), row));
    }
    model.evaluate();
    let mut model = UserModel::from_model(model);
    let before = cells(&model);
    let mut expected: Vec<&(String, String, i32)> = Vec::new();
    for row in &rows {
        if !expected
            .iter()
            .any(|kept| (&kept.0, &kept.1) == (&row.0, &row.1))
        {
            expected.push(row);
        }
    }
    let result = dedupe(&mut model, &area(1, 1, 3, 1000), &[1, 2]);
    assert_eq!(result.removed as usize, 1000 - expected.len());
    assert_eq!(result.remaining as usize, expected.len());
    for (row, kept) in (1..).zip(&expected) {
        assert_eq!(model.get_cell_content(0, row, 1).unwrap(), kept.0);
        let original = before.get(&(kept.2, 2)).unwrap();
        assert_eq!(
            model
                .get_model()
                .workbook
                .worksheet(0)
                .unwrap()
                .cell(row, 2),
            Some(original)
        );
        assert_eq!(
            model.get_cell_content(0, row, 3).unwrap(),
            format!("=A{row}*2")
        );
    }
    let freed: BTreeMap<_, _> = cells(&model)
        .into_iter()
        .filter(|((row, _), _)| *row > expected.len() as i32)
        .collect();
    assert!(freed.is_empty());
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
}

#[test]
fn a_dynamic_anchor_kind_is_kept_when_it_moves() {
    let mut model = table(&[&["a"], &["a"], &["b", "=SEQUENCE(1)"]]);
    dedupe(&mut model, &area(1, 1, 2, 3), &[1]);
    match model.get_model().workbook.worksheet(0).unwrap().cell(2, 2) {
        Some(Cell::ArrayFormula(array)) => assert_eq!(array.kind, ArrayKind::Dynamic),
        other => panic!("no dynamic anchor at B2: {other:?}"),
    }
}

#[test]
fn a_removal_and_the_edit_after_it_update_a_kept_criteria_total_by_delta() {
    let mut model = UserModel::new_empty("dedupe", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for (row, (key, amount)) in (1..).zip([(3, 10), (3, 20), (4, 30), (5, 40), (5, 50), (1, 60)]) {
        model.set_user_input(0, row, 1, &key.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, &amount.to_string())
            .unwrap();
    }
    model
        .set_user_input(0, 1, 4, "=SUMIF($A$1:$A$1100,\">2\",$B$1:$B$1100)")
        .unwrap();
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(model.get_formatted_cell_value(0, 1, 4).unwrap(), "150");

    let before = model.get_model().criteria_deltas();
    assert_eq!(
        dedupe(&mut model, &area(1, 1, 2, 6), &[1]),
        removed(2, 4, 0)
    );
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.get_model().criteria_deltas(), before + 1);
    assert_eq!(model.get_formatted_cell_value(0, 1, 4).unwrap(), "80");

    model.set_user_input(0, 1, 2, "15").unwrap();
    assert_eq!(model.get_model().criteria_deltas(), before + 2);
    assert_eq!(model.get_formatted_cell_value(0, 1, 4).unwrap(), "85");
}
