#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::types::{ArrayKind, Cell, Row};
use crate::{Recalculation, UserModel};

const VALUES: [&str; 14] = [
    "12",
    "5%",
    "$5",
    "2026-02-01",
    "text",
    "'007",
    "",
    "true",
    "#N/A",
    "=B1*2",
    "=SUM(B1:B4)",
    "+1+2",
    "two\nlines",
    "=SEQUENCE(2)",
];

fn snapshot(model: &UserModel) -> (Vec<(i32, i32, Cell)>, Vec<String>, Vec<Row>) {
    let worksheet = model.model.workbook.worksheet(0).unwrap();
    let mut cells: Vec<_> = worksheet
        .sheet_data
        .iter()
        .map(|(row, column, cell)| (row, column, cell.clone()))
        .collect();
    cells.sort_by_key(|(row, column, _)| (*row, *column));
    let styles = &model.model.workbook.styles;
    let formats = cells
        .iter()
        .map(|(_, _, cell)| styles.get_style(cell.get_style()).unwrap().num_fmt)
        .collect();
    (cells, formats, worksheet.rows.clone())
}

// Text in every other cell of column A, in a font that needs a taller row, and a row whose
// height was set by hand and another hidden.
fn model() -> UserModel<'static> {
    let mut model = new_empty_user_model();
    for row in 1..=14 {
        model.set_user_input(0, row, 2, &format!("${row}")).unwrap();
        if row % 2 == 0 {
            model.set_user_input(0, row, 1, "old").unwrap();
        }
    }
    let area = crate::expressions::types::Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 8,
    };
    model.update_range_style(&area, "font.size", "30").unwrap();
    model.set_rows_height(0, 3, 3, 21.0).unwrap();
    model.set_rows_hidden(0, 4, 4, true).unwrap();
    model
}

#[test]
fn a_batch_stores_what_entering_each_input_stores_as_one_step() {
    for shift in 0..VALUES.len() {
        let inputs: Vec<(i32, i32, String)> = (1..=14)
            .map(|row| {
                let value = VALUES[(row as usize + shift) % VALUES.len()];
                (row, 1, value.to_string())
            })
            .collect();
        let mut one_by_one = model();
        for (row, column, value) in &inputs {
            one_by_one.set_user_input(0, *row, *column, value).unwrap();
        }
        let mut batch = model();
        let before = snapshot(&batch);
        let depth = batch.undo_depth();
        assert!(batch.set_user_inputs(0, inputs).unwrap().is_empty());
        let after = snapshot(&batch);
        assert_eq!(after, snapshot(&one_by_one), "shift {shift}");
        assert_eq!(batch.undo_depth(), depth + 1);
        batch.undo().unwrap();
        assert_eq!(snapshot(&batch), before, "shift {shift} undo");
        batch.redo().unwrap();
        assert_eq!(snapshot(&batch), after, "shift {shift} redo");
    }
}

#[test]
fn a_formula_that_does_not_parse_changes_nothing_and_is_reported() {
    let mut model = model();
    model.set_user_input(0, 1, 1, "=SUM(B1:B2)").unwrap();
    let before = snapshot(&model);
    let depth = model.undo_depth();
    let refused = model
        .set_user_inputs(
            0,
            [
                (1, 1, "=SUM((B1:B2)".to_string()),
                (2, 1, "=B1+*2".to_string()),
            ],
        )
        .unwrap();
    assert_eq!(refused, [0, 1]);
    assert_eq!(snapshot(&model), before);
    assert_eq!(model.undo_depth(), depth);

    let refused = model
        .set_user_inputs(0, [(1, 1, "=B1+*2".to_string()), (2, 1, "7".to_string())])
        .unwrap();
    assert_eq!(refused, [0]);
    assert_eq!(model.get_cell_content(0, 2, 1).unwrap(), "7");
}

#[test]
fn a_formula_over_a_formula_keeps_the_style_of_its_cell() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "$5").unwrap();
    for (row, format) in [(1, "0.000"), (2, "@")] {
        model.set_user_input(0, row, 2, "=A1").unwrap();
        let area = crate::expressions::types::Area {
            sheet: 0,
            row,
            column: 2,
            width: 1,
            height: 1,
        };
        model.update_range_style(&area, "num_fmt", format).unwrap();
    }
    let before = snapshot(&model);
    let inputs = [(1, 2, "=A1+1".to_string()), (2, 2, "=A1+1".to_string())];
    model.set_user_inputs(0, inputs).unwrap();
    let after = snapshot(&model);
    assert_eq!(after.1, ["$#,##0", "0.000", "@"]);
    for row in 1..=2 {
        assert_eq!(model.get_cell_content(0, row, 2).unwrap(), "=A1+1");
        assert_eq!(
            model.model.get_cell_value_by_index(0, row, 2).unwrap(),
            crate::cell::CellValue::Number(6.0)
        );
    }
    model.undo().unwrap();
    assert_eq!(snapshot(&model).1, before.1);
    assert_eq!(model.get_cell_content(0, 2, 2).unwrap(), "=A1");
    model.redo().unwrap();
    assert_eq!(snapshot(&model).1, after.1);
    assert_eq!(model.get_cell_content(0, 2, 2).unwrap(), "=A1+1");
}

#[test]
fn a_batch_is_evaluated_incrementally_and_once() {
    let mut model = new_empty_user_model();
    for row in 1..=50 {
        model.set_user_input(0, row, 1, "1").unwrap();
    }
    model.set_user_input(0, 1, 2, "=SUM(A1:A50)").unwrap();
    let evaluations = model.model.full_evaluations();
    let inputs: Vec<(i32, i32, String)> = (1..=50).map(|row| (row, 1, "2".to_string())).collect();
    model.set_user_inputs(0, inputs).unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "100");
    assert_eq!(model.model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(model.model.full_evaluations(), evaluations);
}

// Redo keeps an index of the shared formulas, which a sheet edit in the same step makes stale.
#[test]
fn redoing_many_formulas_around_sheet_edits_gives_each_cell_its_own() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    let formulas = |sheet: u32, step: i32| -> Vec<(i32, i32, String)> {
        (1..=20)
            .map(|row| (row, 1, format!("=Sheet{}!B{row}+{}", sheet + 1, row * step)))
            .collect()
    };
    model.begin_edit_group().unwrap();
    model.set_user_inputs(1, formulas(1, 1)).unwrap();
    model.set_user_inputs(0, formulas(0, 1)).unwrap();
    model.insert_rows(0, 3, 2).unwrap();
    model.set_user_inputs(0, formulas(0, 2)).unwrap();
    model.delete_sheet(0).unwrap();
    model.set_user_inputs(0, formulas(1, 3)).unwrap();
    model.rename_sheet(0, "Sheet7").unwrap();
    model.set_user_inputs(0, formulas(6, 4)).unwrap();
    model.set_user_input(0, 30, 1, "=Sheet7!B1+3").unwrap();
    model.end_edit_group().unwrap();
    let contents = |model: &UserModel| -> Vec<String> {
        (1..=30)
            .map(|row| model.get_cell_content(0, row, 1).unwrap())
            .collect()
    };
    let after = contents(&model);
    assert_eq!(after[4], "=Sheet7!B5+20");
    model.undo().unwrap();
    model.redo().unwrap();
    assert_eq!(contents(&model), after);
}

#[test]
fn a_formula_over_an_array_formula_of_one_cell_stays_an_array_formula() {
    let mut model = new_empty_user_model();
    for row in 1..=3 {
        model.set_user_input(0, row, 1, &format!("${row}")).unwrap();
    }
    for (row, format) in [(1, "0.000"), (2, "@")] {
        model
            .set_user_array_formula(0, row, 2, 1, 1, "=SUM(A1:A3*A1:A3)")
            .unwrap();
        let area = crate::expressions::types::Area {
            sheet: 0,
            row,
            column: 2,
            width: 1,
            height: 1,
        };
        model.update_range_style(&area, "num_fmt", format).unwrap();
    }
    let holds = |model: &UserModel, formula: &str, value: f64| {
        for row in 1..=2 {
            let worksheet = model.model.workbook.worksheet(0).unwrap();
            assert!(matches!(
                worksheet.cell(row, 2),
                Some(Cell::ArrayFormula(array))
                    if array.kind == ArrayKind::Cse && array.r == (1, 1)
            ));
            assert_eq!(model.get_cell_content(0, row, 2).unwrap(), formula);
            assert_eq!(
                model.model.get_cell_value_by_index(0, row, 2).unwrap(),
                crate::cell::CellValue::Number(value)
            );
        }
    };
    let before = snapshot(&model);
    holds(&model, "=SUM(A1:A3*A1:A3)", 14.0);
    let inputs = [1, 2].map(|row| (row, 2, "=SUM(A1:A3+A1:A3)".to_string()));
    assert!(model.set_user_inputs(0, inputs).unwrap().is_empty());
    let after = snapshot(&model);
    holds(&model, "=SUM(A1:A3+A1:A3)", 12.0);
    assert_eq!(after.1, before.1);
    model.undo().unwrap();
    assert_eq!(snapshot(&model), before);
    model.redo().unwrap();
    assert_eq!(snapshot(&model), after);

    let broken = [(1, 2, "=SUM((A1:A3)".to_string())];
    assert_eq!(model.set_user_inputs(0, broken).unwrap(), [0]);
    assert_eq!(snapshot(&model), after);
}

#[test]
fn a_batch_keeps_its_step_through_a_dump() {
    let mut batch = model();
    let before = snapshot(&batch);
    let inputs: Vec<(i32, i32, String)> = (1..)
        .zip(VALUES)
        .map(|(row, value)| (row, 1, value.to_string()))
        .collect();
    batch.set_user_inputs(0, inputs).unwrap();
    let after = snapshot(&batch);
    let bytes = batch.to_bytes_with_history().unwrap();
    let mut read = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    read.undo().unwrap();
    assert_eq!(snapshot(&read), before);
    read.redo().unwrap();
    assert_eq!(snapshot(&read), after);
}

#[test]
fn a_step_of_many_inputs_reports_every_cell_it_changes() {
    let mut batch = model();
    let inputs = [(2, 1, "=B1".to_string()), (5, 3, "x".to_string())];
    batch.set_user_inputs(0, inputs).unwrap();
    let at = |cells: &[crate::expressions::types::Area]| -> Vec<(i32, i32, i32, i32)> {
        cells
            .iter()
            .map(|area| (area.row, area.column, area.width, area.height))
            .collect()
    };
    let step = batch.undo_cells().unwrap();
    assert_eq!(at(&step.content), [(2, 1, 1, 1), (5, 3, 1, 1)]);
    assert_eq!(at(&step.areas), at(&step.content));
}

#[test]
fn many_cells_take_a_number_format_and_keep_the_rest_of_their_style() {
    let mut model = model();
    let bold = crate::expressions::types::Area {
        sheet: 0,
        row: 2,
        column: 1,
        width: 1,
        height: 1,
    };
    model.update_range_style(&bold, "font.b", "true").unwrap();
    let before = snapshot(&model);
    let depth = model.undo_depth();
    // A cell with content, one with only the style of its area, one that is not stored and one
    // in another column.
    let cells = [(2, 1), (3, 1), (12, 1), (5, 2)];
    model
        .set_cells_number_format(0, &cells, "yyyy-mm-dd")
        .unwrap();
    assert_eq!(model.undo_depth(), depth + 1);
    for (row, column) in cells {
        let style = model.get_cell_style(0, row, column).unwrap();
        assert_eq!(style.num_fmt, "yyyy-mm-dd", "row {row}");
    }
    let style = model.get_cell_style(0, 2, 1).unwrap();
    assert!(style.font.b);
    assert_eq!(style.font.sz, 30.0);
    let after = snapshot(&model);
    model.undo().unwrap();
    assert_eq!(snapshot(&model), before);
    model.redo().unwrap();
    assert_eq!(snapshot(&model), after);
    model
        .set_cells_number_format(0, &cells, "yyyy-mm-dd")
        .unwrap();
    assert_eq!(model.undo_depth(), depth + 1);
}
