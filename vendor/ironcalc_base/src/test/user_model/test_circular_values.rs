#![allow(clippy::unwrap_used)]

// The cells of a circle in a file keep the values it stores until an edit changes something they
// read. Undo gives the values back.

use std::collections::HashMap;

use super::test_cached_arrays::cells;
use crate::constants::LAST_ROW;
use crate::expressions::types::Area;
use crate::types::{Cell, DefinedName, FormulaValue, Table, TableColumn, TableStyleInfo};
use crate::{Model, UserModel};

// (row, column, formula or value, value stored for the formula)
pub(super) type Entry<'e> = (i32, i32, &'e str, Option<f64>);

pub(super) fn stored(cells: &[Entry]) -> Model<'static> {
    let mut seed = Model::new_empty("circles", "en", "UTC", "en").unwrap();
    for (row, column, input, value) in cells {
        seed.set_user_input(0, *row, *column, input.to_string())
            .unwrap();
        if let Some(value) = value {
            let data = &mut seed.workbook.worksheets[0].sheet_data;
            let cell = data.get_mut(*row, *column).unwrap();
            *cell.formula_value_mut().unwrap() = FormulaValue::Number(*value);
        }
    }
    seed
}

// As a file gives the book of `seed`.
pub(super) fn opened(seed: Model) -> UserModel<'static> {
    let mut model = Model::from_workbook(seed.workbook, "en").unwrap();
    model.evaluate_opened().unwrap();
    UserModel::from_model(model)
}

pub(super) fn text(model: &UserModel, row: i32, column: i32) -> String {
    model.get_formatted_cell_value(0, row, column).unwrap()
}

fn column_a(model: &UserModel) -> [String; 3] {
    [1, 2, 3].map(|row| text(model, row, 1))
}

#[track_caller]
pub(super) fn assert_as_evaluated_whole(model: &UserModel) {
    let mut whole = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    whole.evaluate();
    assert_eq!(cells(model), cells(&whole));
}

// A1 and A2 are a circle that reads `read`, with 5 and 7 stored, and A3 only reads it.
fn circle_reading(read: &str) -> [(i32, i32, String, Option<f64>); 3] {
    [
        (1, 1, format!("=A2-2+{read}*0"), Some(5.0)),
        (2, 1, "=A1+2".to_string(), Some(7.0)),
        (3, 1, "=A1*10".to_string(), Some(1.0)),
    ]
}

fn seed_reading(read: &str, others: &[Entry]) -> Model<'static> {
    let circle = circle_reading(read);
    let mut all = others.to_vec();
    all.extend(
        circle
            .iter()
            .map(|(row, column, formula, value)| (*row, *column, formula.as_str(), *value)),
    );
    stored(&all)
}

const KEPT: [&str; 3] = ["5", "7", "50"];
const CIRCULAR: [&str; 3] = ["#CIRC!"; 3];

// `edit` ends the values of the circle; undo gives back every cell, and redo ends them again.
#[track_caller]
fn assert_ends(mut model: UserModel<'static>, edit: impl Fn(&mut UserModel) -> Result<(), String>) {
    assert_eq!(column_a(&model), KEPT);
    let before = cells(&model);
    edit(&mut model).unwrap();
    for _ in 0..2 {
        assert_eq!(column_a(&model), CIRCULAR);
        assert_as_evaluated_whole(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        assert_as_evaluated_whole(&model);
        let bytes = model.to_bytes_with_history().unwrap();
        model = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
        model.evaluate();
        model.redo().unwrap();
    }
}

#[test]
fn every_cell_of_a_circle_is_kept_wherever_the_evaluation_enters_it() {
    // The same ring of three, each time with another cell first in the order of evaluation, read
    // by a cell before it and by one after it.
    let places = [(2, 1), (3, 2), (4, 3)];
    for turn in 0..3 {
        let at = |index: usize| places[(index + turn) % 3];
        let name = |index: usize| {
            let (row, column) = at(index);
            format!("{}{row}", ["A", "B", "C"][column as usize - 1])
        };
        let ring: Vec<(i32, i32, String, Option<f64>)> = (0..3)
            .map(|index| {
                let (row, column) = at(index);
                let formula = format!("={}+1", name(index + 1));
                (row, column, formula, Some(10.0 + index as f64))
            })
            .chain([
                (1, 1, format!("={}*2", name(0)), Some(1.0)),
                (9, 1, format!("={}*3", name(0)), Some(1.0)),
            ])
            .collect();
        let ring: Vec<Entry> = ring
            .iter()
            .map(|(row, column, formula, value)| (*row, *column, formula.as_str(), *value))
            .collect();
        let model = opened(stored(&ring));
        for index in 0..3 {
            let (row, column) = at(index);
            assert_eq!(text(&model, row, column), (10 + index).to_string());
        }
        assert_eq!(text(&model, 1, 1), "20");
        assert_eq!(text(&model, 9, 1), "30");
        assert_as_evaluated_whole(&model);
    }
}

#[test]
fn a_circle_met_once_another_has_its_values_is_kept_too() {
    // The second circle is only entered when the first gives a number.
    let model = opened(stored(&[
        (1, 1, "=A2", Some(4.0)),
        (2, 1, "=A1", Some(4.0)),
        (1, 3, "=IF(A1>1,C2,0)", Some(8.0)),
        (2, 3, "=C1", Some(8.0)),
    ]));
    assert_eq!(text(&model, 1, 1), "4");
    assert_eq!(text(&model, 1, 3), "8");
    assert_eq!(text(&model, 2, 3), "8");
}

#[test]
fn a_cell_that_reads_itself_is_kept_and_a_circle_only_an_offset_closes_is_not() {
    let model = opened(stored(&[
        (1, 1, "=A1+1", Some(3.0)),
        (1, 3, "=OFFSET(D1,1,-1)", Some(6.0)),
        (2, 3, "=C1", Some(6.0)),
        // What an INDIRECT outside of any circle gives is never the value of the file.
        (1, 4, "1", None),
        (1, 6, "=INDIRECT(\"D1\")", Some(99.0)),
        (1, 7, "=F1*2", Some(99.0)),
    ]));
    assert_eq!(text(&model, 1, 1), "3");
    assert_eq!(text(&model, 1, 3), "#CIRC!");
    assert_eq!(text(&model, 2, 3), "#CIRC!");
    assert_eq!(text(&model, 1, 6), "1");
    assert_eq!(text(&model, 1, 7), "2");
    assert_as_evaluated_whole(&model);
}

#[test]
fn an_offset_in_a_circle_the_references_close_is_kept() {
    let model = opened(seed_reading("OFFSET(D1,1,0)", &[]));
    assert_eq!(column_a(&model), KEPT);
}

#[test]
fn a_circle_that_reads_one_without_values_is_circular_too() {
    let without_values = [
        (1, 5, "=E2", None),
        (2, 5, "=E1", None),
        // It reads neither.
        (1, 7, "=G2", Some(3.0)),
        (2, 7, "=G1", Some(3.0)),
    ];
    let through_an_offset = [
        (1, 5, "=OFFSET(F1,1,-1)", Some(6.0)),
        (2, 5, "=E1", Some(6.0)),
        (1, 7, "=G2", Some(3.0)),
        (2, 7, "=G1", Some(3.0)),
    ];
    for read in [without_values, through_an_offset] {
        for from in ["E1", "E2", "IFERROR(E2,0)"] {
            let model = opened(seed_reading(from, &read));
            assert_eq!(column_a(&model), CIRCULAR);
            assert_eq!(text(&model, 1, 7), "3");
            assert_eq!(text(&model, 2, 7), "3");
            assert_as_evaluated_whole(&model);
        }
    }
}

// As a file that asks for a calculation gives it, and whether the book still asks for one.
fn opened_asking(cells: &[Entry]) -> (UserModel<'static>, bool) {
    let mut seed = stored(cells);
    seed.workbook.settings.calculation.full_calculation_on_load = true;
    let model = opened(seed);
    let settings = &model.get_model().workbook.settings;
    let asks = settings.calculation.full_calculation_on_load;
    (model, asks)
}

#[test]
fn zeros_of_a_circle_are_no_values_in_a_file_that_asks_for_a_calculation() {
    let circle = |first, second| {
        [
            (1, 1, "=A2+1", first),
            (2, 1, "=A1+1", second),
            (3, 1, "=A1*2", Some(0.0)),
        ]
    };
    for (first, second) in [(Some(0.0), Some(0.0)), (Some(0.0), None), (None, None)] {
        let (model, asks) = opened_asking(&circle(first, second));
        assert_eq!(column_a(&model), CIRCULAR);
        assert!(!asks);
        assert_as_evaluated_whole(&model);
    }
    let (model, asks) = opened_asking(&circle(Some(0.0), Some(1.0)));
    assert_eq!(column_a(&model), ["0", "1", "0"]);
    assert!(asks);
    let model = opened(stored(&circle(Some(0.0), Some(0.0))));
    assert_eq!(column_a(&model), ["0"; 3]);

    // Something else has no value either, so the request is not only for the circle.
    let mut others = circle(Some(0.0), Some(0.0)).to_vec();
    others.push((1, 3, "=1+1", None));
    let (model, asks) = opened_asking(&others);
    assert_eq!(column_a(&model), CIRCULAR);
    assert!(asks);
}

#[test]
fn a_zero_kept_for_a_function_not_known_is_a_reason_of_its_own_to_ask() {
    for (value, is_own) in [(Some(0.0), true), (None, true), (Some(7.0), false)] {
        let (model, asks) = opened_asking(&[
            (1, 1, "=A2+1", Some(0.0)),
            (2, 1, "=A1+1", Some(0.0)),
            (3, 1, "=A1*2", Some(0.0)),
            (1, 3, "=MYMACRO(1)", value),
        ]);
        assert_eq!(column_a(&model), CIRCULAR);
        assert_eq!(asks, is_own, "{value:?}");
    }
}

// Its numbers go with those of the circle it reads, so nothing is left that Excel would keep.
#[test]
fn a_circle_with_numbers_that_reads_one_of_zeros_shows_the_error_too() {
    let zeros = [
        (1, 5, "=E2", Some(0.0)),
        (2, 5, "=E1", Some(0.0)),
        (1, 7, "=G2", Some(3.0)),
        (2, 7, "=G1", Some(3.0)),
    ];
    for from in ["E1", "IFERROR(E2,0)"] {
        let mut seed = seed_reading(from, &zeros);
        seed.workbook.settings.calculation.full_calculation_on_load = true;
        let model = opened(seed);
        assert_eq!(column_a(&model), CIRCULAR);
        assert_eq!(text(&model, 1, 5), "#CIRC!");
        assert_eq!(text(&model, 1, 7), "3");
        let settings = &model.get_model().workbook.settings;
        assert!(!settings.calculation.full_calculation_on_load);
        assert_as_evaluated_whole(&model);
    }
}

#[test]
fn each_circle_is_taken_by_its_own_values() {
    let (model, asks) = opened_asking(&[
        (1, 1, "=A2+1", Some(0.0)),
        (2, 1, "=A1+1", Some(0.0)),
        (3, 1, "=C2+1", Some(9.0)),
        (1, 3, "=C2-1", Some(4.0)),
        (2, 3, "=C1+1", Some(5.0)),
    ]);
    assert_eq!(column_a(&model), ["#CIRC!", "#CIRC!", "6"]);
    assert_eq!(text(&model, 1, 3), "4");
    assert!(!asks);
}

#[test]
fn a_book_without_circles_keeps_no_track_of_them() {
    let mut model = opened(stored(&[(1, 1, "7", None), (2, 1, "=A1*2", Some(99.0))]));
    assert_eq!(text(&model, 2, 1), "14");
    model.set_user_input(0, 1, 1, "8").unwrap();
    // A circle that is typed has no value to keep either.
    model.set_user_input(0, 1, 2, "=B1").unwrap();
    model.undo().unwrap();
    assert!(!model.model.keeps_circles);
    assert!(model.model.opened_values.is_none());
}

#[test]
fn an_edit_of_what_the_circle_reads_ends_its_values() {
    let through_another = || {
        opened(seed_reading(
            "C1",
            &[(1, 3, "=D1+1", Some(2.0)), (1, 4, "1", None)],
        ))
    };
    assert_ends(through_another(), |model| {
        model.set_user_input(0, 1, 4, "2")
    });
    assert_ends(through_another(), |model| {
        model.set_user_input(0, 1, 3, "=5")
    });
}

#[test]
fn circles_are_looked_for_only_while_a_cell_keeps_a_value() {
    let mut model = opened(seed_reading("C1", &[(1, 5, "1", None)]));
    let before = cells(&model);
    model.set_user_input(0, 1, 5, "2").unwrap();
    assert!(model.model.keeps_circles);
    model.set_user_input(0, 1, 3, "2").unwrap();
    assert!(!model.model.keeps_circles);
    model.set_user_input(0, 1, 5, "3").unwrap();
    assert!(!model.model.keeps_circles);

    // The values are only in the history, also in the one of a dump.
    let bytes = model.to_bytes_with_history().unwrap();
    let mut woken = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    woken.evaluate();
    assert!(!woken.model.keeps_circles);
    for mut model in [model, woken] {
        for _ in 0..3 {
            model.undo().unwrap();
        }
        assert_eq!(cells(&model), before);
        model.set_user_input(0, 1, 3, "4").unwrap();
        assert_eq!(column_a(&model), CIRCULAR);
        assert!(!model.model.keeps_circles);
    }
}

#[test]
fn a_name_the_circle_reads_ends_its_values() {
    let named = || {
        let mut seed = Model::new_empty("circles", "en", "UTC", "en").unwrap();
        seed.new_defined_name("Rate", None, "=3").unwrap();
        for (row, column, formula, value) in circle_reading("Rate") {
            seed.set_user_input(0, row, column, formula).unwrap();
            let data = &mut seed.workbook.worksheets[0].sheet_data;
            let cell = data.get_mut(row, column).unwrap();
            *cell.formula_value_mut().unwrap() = FormulaValue::Number(value.unwrap());
        }
        opened(seed)
    };
    assert_ends(named(), |model| {
        model.update_defined_name("Rate", None, "Rate", None, "=4")
    });
    // Another name does not.
    let mut model = named();
    model.new_defined_name("Other", None, "=1").unwrap();
    assert_eq!(column_a(&model), KEPT);
}

#[test]
fn a_sheet_ends_the_values_of_a_circle_that_counts_them() {
    let counting = || opened(seed_reading("SHEETS()", &[]));
    assert_ends(counting(), |model| model.new_sheet());
    assert_ends(counting(), |model| model.duplicate_sheet(0));
    let mut model = opened(seed_reading("C1", &[]));
    model.new_sheet().unwrap();
    model.rename_sheet(0, "Other").unwrap();
    assert_eq!(column_a(&model), KEPT);
}

// The circle reads `Count`, one of the names of the book.
fn reading_names(names: &[(&str, &str)]) -> UserModel<'static> {
    let mut seed = seed_reading("Count", &[]);
    for (name, formula) in names {
        seed.workbook.defined_names.push(DefinedName {
            name: name.to_string(),
            formula: formula.to_string(),
            sheet_id: None,
            attributes: Vec::new(),
        });
    }
    opened(seed)
}

#[test]
fn a_sheet_ends_the_values_of_a_circle_that_a_name_leads_to_it() {
    let names: [&[(&str, &str)]; 5] = [
        &[("Count", "SHEETS()")],
        &[("Tabs", "SHEETS()"), ("Count", "Tabs+1")],
        &[("Count", "Sheet2!$A$1")],
        &[("Count", "Sheet2!$A$1*2")],
        &[("Later", "Sheet2!$A$1"), ("Count", "Later*2")],
    ];
    for names in names {
        assert_ends(reading_names(names), |model| model.new_sheet());
    }
    assert_ends(reading_names(&[("Count", "Later!$A$1")]), |model| {
        model.rename_sheet(0, "Later")
    });
    for formula in ["3", "Sheet1!$C$1", "Sheet1!$C$1*2"] {
        let mut model = reading_names(&[("Count", formula), ("Tabs", "SHEETS()")]);
        model.new_sheet().unwrap();
        model.rename_sheet(0, "Other").unwrap();
        assert_eq!(column_a(&model), KEPT);
    }
}

#[test]
fn an_array_that_spills_into_what_the_circle_reads_ends_its_values() {
    // C3 is not a cell of the edit, and nothing but the evaluation says that it changes.
    assert_ends(opened(seed_reading("C3", &[])), |model| {
        model.set_user_input(0, 1, 3, "=SEQUENCE(4)")
    });
}

#[test]
fn a_table_that_grows_ends_the_values_of_the_circle_that_adds_it_up() {
    let tables = |reference: &str| {
        let table = Table {
            name: "Sales".to_string(),
            display_name: "Sales".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: reference.to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns: vec![TableColumn {
                id: 1,
                name: "Price".to_string(),
                ..Default::default()
            }],
            style_info: TableStyleInfo::default(),
            has_filters: false,
        };
        HashMap::from([("Sales".to_string(), table)])
    };
    let mut seed = Model::new_empty("circles", "en", "UTC", "en").unwrap();
    seed.workbook.tables = tables("C1:C3");
    seed.set_parser_tables(tables("C1:C3"));
    for (row, column, formula, value) in circle_reading("SUM(Sales[Price])") {
        seed.set_user_input(0, row, column, formula).unwrap();
        let data = &mut seed.workbook.worksheets[0].sheet_data;
        let cell = data.get_mut(row, column).unwrap();
        *cell.formula_value_mut().unwrap() = FormulaValue::Number(value.unwrap());
    }
    let mut model = opened(seed);
    assert_eq!(column_a(&model), KEPT);

    // The cell below the table joins it, as the engine does after the edit.
    model.set_user_input(0, 4, 3, "2").unwrap();
    assert_eq!(column_a(&model), KEPT);
    model.set_parser_tables(tables("C1:C4"));
    assert_eq!(column_a(&model), CIRCULAR);
    assert_as_evaluated_whole(&model);
    for _ in 0..2 {
        model.undo().unwrap();
        model.set_parser_tables(tables("C1:C3"));
        assert_eq!(column_a(&model), KEPT);
        model.redo().unwrap();
        model.set_parser_tables(tables("C1:C4"));
        assert_eq!(column_a(&model), CIRCULAR);
    }
}

#[test]
fn lines_inserted_in_a_range_end_the_values_only_where_blanks_count() {
    let values = [(1, 3, "1", None), (4, 3, "2", None)];
    let mut model = opened(seed_reading("SUM(C1:C4)", &values));
    model.insert_rows(0, 4, 1).unwrap();
    assert_eq!(column_a(&model), KEPT);
    // It reads the range as it is now.
    model.set_user_input(0, 5, 3, "3").unwrap();
    assert_eq!(column_a(&model), CIRCULAR);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(column_a(&model), KEPT);
    assert_as_evaluated_whole(&model);

    assert_ends(
        opened(seed_reading("COUNTBLANK(C1:C4)", &values)),
        |model| model.insert_rows(0, 4, 1),
    );
    assert_ends(opened(seed_reading("SUM(C1:C6)", &values)), |model| {
        model.delete_rows(0, 5, 1)
    });
}

#[test]
fn rows_and_columns_dragged_over_the_sheet_of_a_circle_end_its_values() {
    type Drag = fn(&mut UserModel) -> Result<(), String>;
    let drags: [(Drag, [(i32, i32); 3]); 5] = [
        // The circle, down and to the right.
        (|m| m.move_rows_action(0, 1, 3, 4), [(5, 1), (6, 1), (7, 1)]),
        (
            |m| m.move_columns_action(0, 1, 1, 4),
            [(1, 5), (2, 5), (3, 5)],
        ),
        // A row of it.
        (|m| m.move_rows_action(0, 2, 1, 4), [(1, 1), (6, 1), (2, 1)]),
        // What is beside it, and what it reads.
        (|m| m.move_rows_action(0, 8, 1, 2), [(1, 1), (2, 1), (3, 1)]),
        (
            |m| m.move_columns_action(0, 3, 1, 2),
            [(1, 1), (2, 1), (3, 1)],
        ),
    ];
    for (drag, places) in drags {
        let mut model = opened(seed_reading("C1", &[(1, 3, "1", None), (8, 5, "2", None)]));
        assert_eq!(column_a(&model), KEPT);
        let before = cells(&model);
        drag(&mut model).unwrap();
        for _ in 0..2 {
            for (row, column) in places {
                assert_eq!(text(&model, row, column), "#CIRC!");
            }
            assert_as_evaluated_whole(&model);
            model.undo().unwrap();
            assert_eq!(cells(&model), before);
            assert_as_evaluated_whole(&model);
            model.redo().unwrap();
        }
    }
}

#[test]
fn an_edit_that_is_refused_ends_no_value() {
    let last = [(4, 3, "2", None), (LAST_ROW, 5, "9", None)];
    let mut model = opened(seed_reading("COUNTBLANK(C1:C4)", &last));
    let before = cells(&model);
    assert!(model.insert_rows(0, 4, 1).is_err());
    assert_eq!(cells(&model), before);
    assert!(!model.can_undo());

    let mut model = opened(seed_reading("SHEETS()", &[]));
    let before = cells(&model);
    assert!(model.rename_sheet(0, "not [valid]").is_err());
    assert!(model.delete_sheet(0).is_err());
    assert_eq!(cells(&model), before);
}

#[test]
fn a_step_that_ends_several_circles_gives_all_of_them_back() {
    let two_circles = || {
        opened(stored(&[
            (1, 1, "=B1+C1*0", Some(4.0)),
            (1, 2, "=A1", Some(4.0)),
            (6, 1, "=B6+C6*0", Some(8.0)),
            (6, 2, "=A6", Some(8.0)),
            (9, 1, "=A1+A6", Some(1.0)),
        ]))
    };
    let steps = |model: &mut UserModel| {
        model.begin_edit_group().unwrap();
        model.set_user_input(0, 1, 3, "2").unwrap();
        model.insert_rows(0, 3, 2).unwrap();
        model.set_user_input(0, 8, 3, "3").unwrap();
        // A cell of a circle that already ended is replaced.
        model.set_user_input(0, 1, 2, "7").unwrap();
    };
    let mut model = two_circles();
    let before = cells(&model);
    steps(&mut model);
    model.end_edit_group().unwrap();
    for _ in 0..2 {
        assert_eq!(text(&model, 1, 1), "7");
        assert_eq!(text(&model, 8, 1), "#CIRC!");
        assert_eq!(text(&model, 11, 1), "#CIRC!");
        assert_as_evaluated_whole(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        model.redo().unwrap();
    }

    let mut model = two_circles();
    steps(&mut model);
    model.abandon_edit_group().unwrap();
    assert_eq!(cells(&model), before);
    // What was given back is still watched.
    model.set_user_input(0, 6, 3, "3").unwrap();
    assert_eq!(text(&model, 6, 1), "#CIRC!");
    assert_eq!(text(&model, 1, 1), "4");
}

#[test]
fn a_copied_cell_of_a_circle_is_pasted_as_its_formula() {
    let mut model = opened(seed_reading("C1", &[]));
    model.set_selected_cell(2, 1).unwrap();
    model.set_selected_range(2, 1, 2, 1).unwrap();
    let copy = model.copy_to_clipboard().unwrap();
    model.set_selected_cell(2, 5).unwrap();
    model
        .paste_from_clipboard(0, (2, 1, 2, 1), &copy.data, false)
        .unwrap();
    assert_eq!(text(&model, 2, 5), "2");
    assert_eq!(column_a(&model), KEPT);
}

#[test]
fn a_circle_whose_row_moves_up_over_a_duplicate_ends_its_values() {
    let mut model = opened(stored(&[
        (1, 1, "a", None),
        (2, 1, "a", None),
        (3, 1, "b", None),
        (3, 2, "=C3", Some(4.0)),
        (3, 3, "=B3", Some(4.0)),
    ]));
    assert_eq!(text(&model, 3, 2), "4");
    let before = cells(&model);
    let area = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 3,
        height: 3,
    };
    model.remove_duplicate_rows(&area, 0, &[1]).unwrap();
    for _ in 0..2 {
        assert_eq!(model.get_cell_content(0, 2, 2).unwrap(), "=C2");
        assert_eq!(text(&model, 2, 2), "#CIRC!");
        assert_eq!(text(&model, 2, 3), "#CIRC!");
        assert_as_evaluated_whole(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        model.redo().unwrap();
    }
}

// Every row reads A1, which adds them all up: as many cells as a real file can have in one circle.
#[test]
fn a_circle_of_very_many_cells_is_kept_ended_and_given_back() {
    const ROWS: i32 = 200_000;
    let mut seed = stored(&[
        (1, 1, "=SUM(H:H)", Some(3.0)),
        (1, 4, "1", None),
        (1, 8, "=D1+$A$1*0", Some(6.0)),
    ]);
    let data = &mut seed.workbook.worksheets[0].sheet_data;
    let formula = data.get(1, 8).unwrap().get_formula().unwrap();
    for row in 2..=ROWS {
        let cell = Cell::CellFormula {
            f: formula,
            s: 0,
            v: FormulaValue::Number(6.0),
        };
        data.insert(row, 8, cell);
    }
    let mut model = opened(seed);
    let shown = |model: &UserModel| [(1, 1), (1, 8), (ROWS, 8)].map(|(r, c)| text(model, r, c));
    assert_eq!(shown(&model), ["3", "6", "6"]);
    model.set_user_input(0, 9, 5, "1").unwrap();
    assert_eq!(shown(&model), ["3", "6", "6"]);
    model.set_user_input(0, 7, 4, "1").unwrap();
    assert_eq!(shown(&model), CIRCULAR);
    model.undo().unwrap();
    assert_eq!(shown(&model), ["3", "6", "6"]);
}
