#![allow(clippy::unwrap_used, clippy::panic)]

use crate::data_table::DataTable;
use crate::expressions::types::Area;
use crate::test::user_model::test_cached_arrays::cells;
use crate::types::{ArrayKind, Cell, FormulaValue, SpillValue};
use crate::{LeftToExcel, Model, UserModel};

// B1 and B2 are the inputs, B4 the formula, C4:E4 and B5:B7 the values tried and C5:E7 the
// results, as a workbook of Excel has them. C7 holds a text and B9 reads a result.
fn data_table() -> UserModel<'static> {
    let mut seed = Model::new_empty("table", "en", "UTC", "en").unwrap();
    for (row, column, input) in [
        (1, 2, "5"),
        (2, 2, "7"),
        (4, 2, "=B1*B2"),
        (4, 3, "1"),
        (4, 4, "2"),
        (4, 5, "3"),
        (5, 2, "10"),
        (6, 2, "20"),
        (7, 2, "30"),
        (5, 3, "=TABLE(B1,B2)"),
        (9, 2, "=D6+1"),
    ] {
        seed.set_user_input(0, row, column, input.to_string())
            .unwrap();
    }
    let mut book = seed.workbook;
    let data = &mut book.worksheets[0].sheet_data;
    let formula = data.get(5, 3).unwrap().get_formula().unwrap();
    let attributes = [
        ("t", "dataTable"),
        ("ref", "C5:E7"),
        ("dt2D", "1"),
        ("dtr", "1"),
        ("r1", "B1"),
        ("r2", "B2"),
    ];
    let read = DataTable::read(attributes, 5, 3).unwrap();
    let kind = ArrayKind::DataTable(read.table);
    for row in 5..=7 {
        for column in 3..=5 {
            let value = f64::from((column - 2) * (row - 4) * 10);
            let cell = match (row, column) {
                (5, 3) => {
                    let value = FormulaValue::Number(value);
                    Cell::new_array_formula(formula, 0, read.size, kind.clone(), value)
                }
                (7, 3) => Cell::new_spill_cell(0, (5, 3), SpillValue::Text("007".to_string())),
                _ => Cell::new_spill_cell(0, (5, 3), SpillValue::Number(value)),
            };
            data.insert(row, column, cell);
        }
    }
    let mut model = Model::from_workbook(book, "en").unwrap();
    model.evaluate_opened().unwrap();
    UserModel::from_model(model)
}

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

// The attributes a save would write for the table of the cell.
fn written(model: &UserModel, row: i32, column: i32) -> Vec<(&'static str, String)> {
    let model = model.get_model();
    let cell = model.workbook.worksheets[0].cell(row, column).unwrap();
    let Cell::ArrayFormula(array) = cell else {
        panic!("no data table at {row}, {column}: {cell:?}");
    };
    let node = &model.parsed_formulas[0][array.f as usize].0;
    cell.data_table()
        .unwrap()
        .attributes_at(row, column, array.r, node)
        .unwrap()
}

fn places(model: &UserModel, row: i32, column: i32) -> Vec<String> {
    written(model, row, column)
        .into_iter()
        .filter(|(name, _)| ["ref", "r1", "r2"].contains(name))
        .map(|(_, value)| value)
        .collect()
}

#[test]
fn a_data_table_keeps_its_values_and_is_counted() {
    let mut model = data_table();
    assert_eq!(model.data_tables(), 1);
    assert!(model.unknown_functions().is_empty());
    let before = cells(&model);
    model.set_user_input(0, 1, 2, "500").unwrap();
    model.evaluate();
    for (row, column) in [(5, 3), (6, 4), (7, 5), (9, 2)] {
        let cell = model.get_model().workbook.worksheets[0].cell(row, column);
        assert_eq!(cell, before.get(&(row, column)));
    }
    assert_eq!(model.get_formatted_cell_value(0, 9, 2).unwrap(), "41");
}

#[test]
fn a_data_table_is_left_to_excel_while_it_is_there() {
    let mut model = data_table();
    let left = |model: &UserModel| model.get_model().left_to_excel();
    assert_eq!(left(&model), LeftToExcel::Formulas);
    model.range_clear_contents(&area(5, 3, 3, 3)).unwrap();
    assert_eq!(left(&model), LeftToExcel::Nothing);
    model.undo().unwrap();
    // A name cannot make its formula one that is calculated here.
    let text = "=LAMBDA(a,b,a+b)";
    model.new_defined_name("TABLE", None, text).unwrap();
    assert_eq!(left(&model), LeftToExcel::Formulas);
}

#[test]
fn a_data_table_and_its_inputs_move_with_their_lines() {
    type Step = fn(&mut UserModel) -> Result<(), String>;
    let steps: [(Step, (i32, i32), [&str; 3]); 6] = [
        (|m| m.insert_rows(0, 1, 2), (7, 3), ["C7:E9", "B3", "B4"]),
        (|m| m.insert_rows(0, 2, 1), (6, 3), ["C6:E8", "B1", "B3"]),
        (|m| m.insert_rows(0, 4, 1), (6, 3), ["C6:E8", "B1", "B2"]),
        (|m| m.insert_columns(0, 1, 1), (5, 4), ["D5:F7", "C1", "C2"]),
        (|m| m.delete_columns(0, 1, 1), (5, 2), ["B5:D7", "A1", "A2"]),
        (|m| m.delete_rows(0, 3, 1), (4, 3), ["C4:E6", "B1", "B2"]),
    ];
    for (step, at, expected) in steps {
        let mut model = data_table();
        let before = cells(&model);
        step(&mut model).unwrap();
        assert_eq!(places(&model, at.0, at.1), expected);
        let after = cells(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        assert_eq!(places(&model, 5, 3), ["C5:E7", "B1", "B2"]);
        model.redo().unwrap();
        assert_eq!(cells(&model), after);
    }
}

#[test]
fn a_data_table_goes_whole_with_its_header() {
    let mut model = data_table();
    let before = cells(&model);
    model.delete_rows(0, 4, 4).unwrap();
    assert!(cells(&model)
        .values()
        .all(|cell| cell.data_table().is_none()));
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.range_clear_contents(&area(5, 3, 3, 3)).unwrap();
    assert!(cells(&model)
        .values()
        .all(|cell| cell.data_table().is_none()));
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
}

#[test]
fn an_edit_that_would_break_a_data_table_changes_nothing() {
    type Step = fn(&mut UserModel) -> Result<(), String>;
    let steps: [Step; 14] = [
        |m| m.set_user_input(0, 5, 3, "1"),
        |m| m.set_user_input(0, 6, 4, ""),
        |m| m.range_clear_contents(&area(5, 3, 3, 1)),
        |m| m.insert_rows(0, 5, 1),
        |m| m.insert_rows(0, 7, 1),
        |m| m.delete_rows(0, 4, 1),
        |m| m.delete_rows(0, 5, 3),
        |m| m.insert_columns(0, 3, 1),
        |m| m.delete_columns(0, 4, 1),
        // The inputs, on lines the table is not on.
        |m| m.delete_rows(0, 1, 1),
        |m| m.delete_rows(0, 2, 2),
        |m| cut(m, [5, 3, 7, 5], (12, 3)),
        |m| cut(m, [1, 2, 7, 5], (12, 3)),
        |m| cut(m, [9, 2, 9, 2], (1, 2)),
    ];
    let mut model = data_table();
    let before = cells(&model);
    for (index, step) in steps.into_iter().enumerate() {
        assert!(step(&mut model).is_err(), "{index}");
        assert_eq!(cells(&model), before, "{index}");
    }
    assert!(!model.can_undo());
}

fn cut(
    model: &mut UserModel,
    [row, column, last_row, last_column]: [i32; 4],
    to: (i32, i32),
) -> Result<(), String> {
    paste(model, [row, column, last_row, last_column], to, true)
}

fn paste(
    model: &mut UserModel,
    range: [i32; 4],
    to: (i32, i32),
    is_cut: bool,
) -> Result<(), String> {
    let [row, column, last_row, last_column] = range;
    let copied = model.copy_range_to_clipboard(0, range, last_row, last_column, || Ok(()))?;
    model.set_selected_cell(to.0, to.1)?;
    let source = (row, column, last_row, last_column);
    model.paste_from_clipboard(0, source, &copied.data, is_cut)
}

#[test]
fn a_kept_data_table_is_not_put_back_without_its_inputs() {
    let mut model = data_table();
    let kept = cells(&model)[&(5, 3)].clone();
    let before = cells(&model);
    for formula in ["=TABLE(#REF!,B2)", "=TABLE(B1,)", "=TABLE(B1,Other!B2)"] {
        let other = Cell::new_number(5.0, 0);
        let put = vec![
            (5, 1, None, other),
            (5, 3, Some(formula.to_string()), kept.clone()),
        ];
        assert!(model.set_kept_cells(0, put).is_err(), "{formula}");
        assert_eq!(cells(&model), before, "{formula}");
    }
    let put = vec![(5, 3, Some("=TABLE(B1,B2)".to_string()), kept)];
    model.set_kept_cells(0, put).unwrap();
    assert_eq!(places(&model, 5, 3), ["C5:E7", "B1", "B2"]);
}

#[test]
fn a_cut_input_is_still_the_one_of_the_table() {
    let mut model = data_table();
    cut(&mut model, [1, 2, 1, 2], (1, 8)).unwrap();
    assert_eq!(places(&model, 5, 3), ["C5:E7", "H1", "B2"]);
    model.undo().unwrap();
    assert_eq!(places(&model, 5, 3), ["C5:E7", "B1", "B2"]);
}

#[test]
fn copies_of_its_cells_are_values() {
    let mut model = data_table();
    paste(&mut model, [5, 3, 7, 5], (12, 3), false).unwrap();
    let content = |model: &UserModel, row, column| model.get_cell_content(0, row, column).unwrap();
    assert_eq!(content(&model, 12, 3), "10");
    assert_eq!(content(&model, 14, 5), "90");
    // A text that reads as a number stays a text.
    let is_text = |model: &UserModel, row, column| {
        let cell = model.get_model().workbook.worksheets[0].cell(row, column);
        matches!(cell, Some(Cell::SharedString { .. }))
    };
    assert!(is_text(&model, 14, 3));
    assert_eq!(model.get_formatted_cell_value(0, 14, 3).unwrap(), "007");

    for (at, copied) in [((5, 3), "10"), ((6, 4), "40"), ((4, 2), "=B1*B2")] {
        let content = model.get_model().get_copied_cell_content(0, at.0, at.1);
        assert_eq!(content.unwrap(), copied);
    }

    let extended = |model: &UserModel, row, column, to: (i32, i32)| {
        model
            .get_model()
            .extend_to(0, row, column, to.0, to.1)
            .unwrap()
    };
    assert_eq!(extended(&model, 5, 3, (20, 3)), "10");
    assert_eq!(extended(&model, 5, 3, (5, 3)), "=TABLE(B1,B2)");
    assert_eq!(extended(&model, 6, 4, (20, 3)), "40");
    assert_eq!(extended(&model, 7, 3, (20, 3)), "'007");
}
