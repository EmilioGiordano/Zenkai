#![allow(clippy::unwrap_used)]

use crate::constants::LAST_ROW;
use crate::expressions::types::Area;
use crate::test::user_model::util::new_empty_user_model;
use crate::UserModel;

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

#[test]
fn fill_style_copies_the_whole_style_and_undo_redo_restore_it() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "3/15/2024").unwrap();
    model
        .update_range_style(&area(1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(1, 1, 1, 1), "fill.bg_color", "#FF0000")
        .unwrap();
    model.set_user_input(0, 3, 1, "x").unwrap();
    let source = model.get_cell_style(0, 1, 1).unwrap();
    let old = model.get_cell_style(0, 3, 1).unwrap();

    model.fill_style((1, 1), &area(2, 1, 1, 4)).unwrap();
    for row in 2..=5 {
        assert_eq!(model.get_cell_style(0, row, 1).unwrap(), source, "{row}");
    }
    model.undo().unwrap();
    assert_eq!(model.get_cell_style(0, 3, 1).unwrap(), old);
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(2, 1)
        .is_none());
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(5, 1)
        .is_none());
    model.redo().unwrap();
    assert_eq!(model.get_cell_style(0, 5, 1).unwrap(), source);
}

#[test]
fn fill_style_of_an_empty_cell_passes_its_column_style_on() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(1, 1, 1, crate::constants::LAST_ROW), "font.i", "true")
        .unwrap();
    model.set_user_input(0, 1, 2, "kept").unwrap();
    model.fill_style((1, 1), &area(1, 2, 1, 2)).unwrap();
    assert!(model.get_cell_style(0, 2, 2).unwrap().font.i);
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "kept");
}

#[test]
fn fill_style_rejects_an_area_outside_the_sheet() {
    let mut model = new_empty_user_model();
    assert!(model.fill_style((1, 1), &area(0, 1, 1, 1)).is_err());
    assert!(model
        .fill_style((1, 1), &area(crate::constants::LAST_ROW, 1, 1, 2))
        .is_err());
    assert!(!model.can_undo());
}

#[test]
fn undo_and_redo_report_the_filled_area() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.fill_style((1, 1), &area(2, 1, 2, 3)).unwrap();
    let reported = |cells: crate::StepCells| {
        cells
            .areas
            .iter()
            .map(|a| (a.sheet, a.row, a.column, a.width, a.height))
            .collect::<Vec<_>>()
    };
    assert_eq!(reported(model.undo_cells().unwrap()), vec![(0, 2, 1, 2, 3)]);
    model.undo().unwrap();
    assert_eq!(reported(model.redo_cells().unwrap()), vec![(0, 2, 1, 2, 3)]);
}

#[test]
fn two_fills_then_undo_twice_restore_the_state_before_both() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "3/15/2024").unwrap();
    model.set_user_input(0, 3, 1, "x").unwrap();
    let before = model.get_cell_style(0, 3, 1).unwrap();
    model.fill_style((1, 1), &area(2, 1, 1, 3)).unwrap();
    model.set_user_input(0, 3, 1, "typed").unwrap();
    model
        .update_range_style(&area(4, 1, 1, 1), "font.b", "true")
        .unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_cell_style(0, 3, 1).unwrap(), before);
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(2, 1)
        .is_none());
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(4, 1)
        .is_none());
}

#[test]
fn fills_on_the_undo_and_redo_stacks_survive_the_history_round_trip() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "3/15/2024").unwrap();
    model
        .update_range_style(&area(1, 1, 1, 1), "font.b", "true")
        .unwrap();
    let source = model.get_cell_style(0, 1, 1).unwrap();
    model.fill_style((1, 1), &area(2, 1, 1, 2)).unwrap();
    model.fill_style((1, 1), &area(5, 1, 1, 2)).unwrap();
    model.undo().unwrap();
    let bytes = model.to_bytes_with_history().unwrap();
    let mut restored = crate::UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    assert_eq!(restored.get_cell_style(0, 3, 1).unwrap(), source);
    assert!(restored
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(5, 1)
        .is_none());
    restored.redo().unwrap();
    assert_eq!(restored.get_cell_style(0, 6, 1).unwrap(), source);
    restored.undo().unwrap();
    restored.undo().unwrap();
    assert!(restored
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(2, 1)
        .is_none());
    restored.redo().unwrap();
    assert_eq!(restored.get_cell_style(0, 2, 1).unwrap(), source);
}

#[test]
fn fill_style_index_puts_back_a_format_read_before_it_was_cleared() {
    let mut model = new_empty_user_model();
    let column = area(1, 2, 1, crate::constants::LAST_ROW);
    model.update_range_style(&column, "font.b", "true").unwrap();
    let bold = model.model.get_cell_style_index(0, 3, 2).unwrap();
    model.range_clear_formatting(&column).unwrap();
    assert!(!model.get_cell_style(0, 3, 2).unwrap().font.b);

    model.fill_style_index(bold, &area(3, 2, 1, 2)).unwrap();
    assert!(model.get_cell_style(0, 3, 2).unwrap().font.b);
    assert!(model.get_cell_style(0, 4, 2).unwrap().font.b);
    assert!(!model.get_cell_style(0, 5, 2).unwrap().font.b);
    model.undo().unwrap();
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(3, 2)
        .is_none());
    model.redo().unwrap();
    assert!(model.get_cell_style(0, 4, 2).unwrap().font.b);
}

#[test]
fn fill_style_index_rejects_a_style_the_workbook_lacks() {
    let mut model = new_empty_user_model();
    let count = i32::try_from(model.model.workbook.styles.cell_xfs.len()).unwrap();
    assert!(model.fill_style_index(count, &area(1, 1, 1, 1)).is_err());
    assert!(model.fill_style_index(-1, &area(1, 1, 1, 1)).is_err());
    assert!(!model.can_undo());
}

#[test]
fn scattered_cells_take_styles_and_only_those_that_change_are_written() {
    let mut model = new_empty_user_model();
    let column = area(1, 2, 1, LAST_ROW);
    model.update_range_style(&column, "font.b", "true").unwrap();
    model.set_user_input(0, 1, 1, "10%").unwrap();
    model.set_user_input(0, 3, 1, "x").unwrap();
    let bold = model.model.get_cell_style_index(0, 1, 2).unwrap();
    let percent = model.model.get_cell_style_index(0, 1, 1).unwrap();
    let is_cell = |model: &UserModel, row, column| {
        let worksheet = model.model.workbook.worksheet(0).unwrap();
        worksheet.cell(row, column).is_some()
    };
    let style = |model: &UserModel, row, column| {
        let index = model.model.get_cell_style_index(0, row, column);
        index.unwrap()
    };

    let cells = [
        (2, 1, percent),
        (3, 1, bold),
        (4, 1, 0),
        (2, 2, bold),
        (4, 2, percent),
    ];
    model.set_cells_style_index(0, cells).unwrap();
    let assert_given = |model: &UserModel| {
        for (row, column, index) in cells {
            assert_eq!(style(model, row, column), index, "{row}, {column}");
        }
        assert!(!is_cell(model, 4, 1));
        assert!(!is_cell(model, 2, 2));
        assert_eq!(model.get_formatted_cell_value(0, 3, 1), Ok("x".to_string()));
    };
    assert_given(&model);
    model.undo().unwrap();
    assert!(!is_cell(&model, 2, 1));
    assert_eq!(style(&model, 3, 1), 0);
    assert_eq!(style(&model, 4, 2), bold);
    model.redo().unwrap();
    assert_given(&model);

    let depth = model.undo_depth();
    model.set_cells_style_index(0, cells).unwrap();
    assert_eq!(model.undo_depth(), depth);
}

#[test]
fn a_style_the_workbook_lacks_or_a_cell_outside_the_sheet_changes_nothing() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "10%").unwrap();
    let percent = model.model.get_cell_style_index(0, 1, 1).unwrap();
    let depth = model.undo_depth();
    for wrong in [(3, 1, 1_000), (3, 1, -1), (0, 1, percent), (1, 0, percent)] {
        let cells = [(2, 1, percent), wrong];
        assert!(model.set_cells_style_index(0, cells).is_err(), "{wrong:?}");
    }
    assert_eq!(model.model.get_cell_style_index(0, 2, 1), Ok(0));
    assert_eq!(model.undo_depth(), depth);
}

// (1, 5) gets a format of its own and then a spill, in one step whose undo takes the format
// back while the spill is still there.
#[test]
fn undoing_a_format_under_a_new_spill_gives_the_column_format_back() {
    type Format = fn(&mut UserModel, i32);
    let filled: Format = |model, italic| {
        model.fill_style_index(italic, &area(1, 5, 1, 1)).unwrap();
    };
    let updated: Format = |model, _| {
        model
            .update_range_style(&area(1, 5, 1, 1), "font.i", "true")
            .unwrap();
    };
    for format in [filled, updated] {
        let mut model = new_empty_user_model();
        model
            .update_range_style(&area(1, 5, 1, LAST_ROW), "font.b", "true")
            .unwrap();
        model
            .update_range_style(&area(9, 9, 1, 1), "font.i", "true")
            .unwrap();
        let italic = model.model.get_cell_style_index(0, 9, 9).unwrap();
        model.set_user_input(0, 1, 1, "1").unwrap();
        model.set_user_input(0, 1, 4, "=SEQUENCE(1,A1)").unwrap();
        model.begin_edit_group().unwrap();
        model.resume_evaluation();
        format(&mut model, italic);
        model.set_user_input(0, 1, 1, "2").unwrap();
        assert_eq!(model.get_formatted_cell_value(0, 1, 5), Ok("2".to_string()));
        model.end_edit_group().unwrap();
        model.undo().unwrap();
        assert_eq!(model.get_formatted_cell_value(0, 1, 5), Ok(String::new()));
        assert!(model.get_cell_style(0, 1, 5).unwrap().font.b);
        assert!(!model.get_cell_style(0, 1, 5).unwrap().font.i);
    }
}
