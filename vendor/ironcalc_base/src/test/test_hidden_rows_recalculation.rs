#![allow(clippy::unwrap_used)]

use crate::cf_types::{CfRuleInput, ValueOperator};
use crate::dependency_index::CellKey;
use crate::types::{AutoFilter, Color, Dxf, Fill, FilterColumn, FilterCriteria};
use crate::user_model::recalculation::PendingRecalculation;
use crate::{Model, Recalculation, UserModel};

const ROWS: i32 = 40;

fn filter_hiding(filtered_rows: Vec<i32>) -> AutoFilter {
    AutoFilter {
        first_row: 1,
        first_column: 1,
        last_row: ROWS,
        last_column: 3,
        columns: vec![FilterColumn {
            column: 0,
            criteria: FilterCriteria::Values {
                values: vec!["1".to_string()],
                blank: false,
            },
            hidden_button: false,
            show_button: true,
        }],
        filtered_rows,
        kept_rows: Vec::new(),
        sort_state: None,
        extensions: String::new(),
    }
}

// Rows of values with a formula in each that reads its row, and a total that does not
// call SUBTOTAL.
fn rows_of_values() -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for row in 1..=ROWS {
        for column in 1..=3 {
            model
                .set_user_input(0, row, column, &(row * column).to_string())
                .unwrap();
        }
        model
            .set_user_input(0, row, 4, &format!("=A{row}+C{row}"))
            .unwrap();
    }
    model.set_user_input(0, 1, 6, "=SUM(A1:C40)").unwrap();
    model
}

// With evaluation paused, what the change leaves for the next evaluation is observable:
// the cells to index and evaluate again, and the sheets whose rows were shown or hidden.
fn pending_after(
    mut model: UserModel<'static>,
    change: impl FnOnce(&mut UserModel),
) -> (Vec<CellKey>, Vec<u32>) {
    model.evaluate();
    model.pause_evaluation();
    change(&mut model);
    match &model.pending_recalculation {
        PendingRecalculation::Cells(edits) | PendingRecalculation::CellsAndRules(edits) => {
            let mut cells = edits.cells.clone();
            cells.sort_unstable();
            (cells, edits.sheets_with_rows_shown_or_hidden.clone())
        }
        PendingRecalculation::Workbook => panic!("the whole workbook is pending"),
    }
}

fn every_way_to_show_or_hide_rows() -> Vec<(&'static str, fn(&mut UserModel))> {
    vec![
        ("scattered", |m| {
            let rows: Vec<(i32, bool)> = (1..=ROWS).map(|row| (row, true)).collect();
            m.set_scattered_rows_hidden(0, &rows).unwrap();
        }),
        ("one at a time", |m| {
            m.set_rows_hidden(0, 1, ROWS, true).unwrap()
        }),
        ("in bulk", |m| {
            m.set_rows_hidden_in_bulk(0, 1, ROWS, true).unwrap()
        }),
        ("filter", |m| {
            m.set_auto_filter(0, Some(filter_hiding((2..=ROWS).collect())))
                .unwrap();
        }),
        // The filter's list and the rows it hides, in one group, as the app writes them.
        ("filter and its rows", |m| filter(m, &[2, 5, 9])),
        ("undo", |m| m.undo().unwrap()),
        ("shown in bulk", |m| {
            m.set_rows_hidden_in_bulk(0, 1, ROWS, false).unwrap();
        }),
    ]
}

// Before, each row shown or hidden put every cell of it on the list, and later the
// formulas calling SUBTOTAL, which the next evaluation indexed and sorted again.
#[test]
fn hiding_rows_leaves_no_cell_to_index_again_only_the_sheet() {
    for (way, change) in every_way_to_show_or_hide_rows() {
        let mut model = rows_of_values();
        for row in 2..=9 {
            model
                .set_user_input(0, row, 6, &format!("=SUBTOTAL(109,A1:A{row})"))
                .unwrap();
        }
        // Something to undo and to show: the rows hidden in bulk.
        model.set_rows_hidden_in_bulk(0, 1, ROWS, true).unwrap();
        if way != "undo" && way != "shown in bulk" {
            model.undo().unwrap();
        }
        assert_eq!(pending_after(model, change), (Vec::new(), vec![0]), "{way}");
    }
}

// The Hide and Unhide commands write a diff for every row of the selection, also for those
// already as asked.
#[test]
fn hiding_rows_already_hidden_leaves_nothing_to_recalculate() {
    let mut model = rows_of_values();
    model.set_rows_hidden(0, 2, 3, true).unwrap();
    assert_eq!(
        pending_after(model, |m| m.set_rows_hidden(0, 2, 3, true).unwrap()),
        (Vec::new(), Vec::new())
    );
    assert_eq!(
        pending_after(rows_of_values(), |m| {
            m.set_rows_hidden(0, 1, ROWS, false).unwrap()
        }),
        (Vec::new(), Vec::new())
    );
    let mut model = rows_of_values();
    model.set_rows_hidden(0, 2, 2, true).unwrap();
    assert_eq!(
        pending_after(model, |m| m.set_rows_hidden(0, 1, 3, true).unwrap()),
        (Vec::new(), vec![0])
    );
}

// What an evaluation after rows of `sheet` were shown or hidden evaluates again.
fn recalculated_for_rows_of(model: &UserModel, sheet: u32) -> Vec<CellKey> {
    let index = &model.model.dependencies.as_ref().unwrap().index;
    let mut cells: Vec<CellKey> = index
        .affected_by(&[], &[sheet])
        .unwrap()
        .into_iter()
        .collect();
    cells.sort_unstable();
    cells
}

#[test]
fn hiding_rows_recalculates_the_formulas_calling_subtotal_and_what_reads_them() {
    let mut model = rows_of_values();
    assert_eq!(recalculated_for_rows_of(&model, 0), Vec::new());
    model
        .set_user_input(0, 2, 6, "=SUBTOTAL(109,A1:A40)")
        .unwrap();
    model
        .set_user_input(0, 3, 6, "=1+SUBTOTAL(9,B1:B40)")
        .unwrap();
    model.set_user_input(0, 4, 6, "=F2*2").unwrap();
    assert_eq!(
        recalculated_for_rows_of(&model, 0),
        vec![(0, 2, 6), (0, 3, 6), (0, 4, 6)]
    );
}

#[test]
fn hiding_rows_recalculates_only_the_formulas_calling_subtotal_over_that_sheet() {
    let mut model = rows_of_values();
    model.new_sheet().unwrap();
    model
        .set_user_input(0, 2, 6, "=SUBTOTAL(109,A1:A40)")
        .unwrap();
    model
        .set_user_input(1, 1, 1, "=SUBTOTAL(9,Sheet1!A1:A3)")
        .unwrap();
    model.set_user_input(1, 2, 1, "=SUBTOTAL(9,B1:B3)").unwrap();
    model
        .set_user_input(1, 3, 1, "=SUBTOTAL(9,Sheet1!A1,B1)")
        .unwrap();
    model.set_user_input(1, 4, 1, "=SUBTOTAL(9,1,2)").unwrap();
    // Those reading both sheets, or naming none, are recalculated for either.
    assert_eq!(
        recalculated_for_rows_of(&model, 0),
        vec![(0, 2, 6), (1, 1, 1), (1, 3, 1), (1, 4, 1)]
    );
    assert_eq!(
        recalculated_for_rows_of(&model, 1),
        vec![(1, 2, 1), (1, 3, 1), (1, 4, 1)]
    );
}

#[test]
fn a_formula_that_stops_calling_subtotal_is_no_longer_recalculated_for_hidden_rows() {
    let mut model = rows_of_values();
    model
        .set_user_input(0, 2, 6, "=SUBTOTAL(109,A1:A40)")
        .unwrap();
    model.set_user_input(0, 2, 6, "=SUM(A1:A40)").unwrap();
    assert_eq!(recalculated_for_rows_of(&model, 0), Vec::new());
}

fn red() -> Dxf {
    Dxf {
        fill: Some(Fill {
            color: Color::Rgb("#FF0000".to_string()),
        }),
        font: None,
        border: None,
        num_fmt: None,
        alignment: None,
    }
}

// SUBTOTAL 9, 109 and 103 over rows that get hidden, by hand and by a filter, formulas and
// conditional formatting reading them, and a SUBTOTAL and a rule on another sheet.
fn workbook_with_subtotals() -> UserModel<'static> {
    let mut model = Model::new_empty("model", "en", "UTC", "en").unwrap();
    model.new_sheet();
    let mut model = UserModel::from_model(model);
    for row in 1..=12 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, &(row * 10).to_string())
            .unwrap();
        model.set_user_input(0, row, 3, "x").unwrap();
    }
    let formulas = [
        "=SUBTOTAL(9,A1:A12)",
        "=SUBTOTAL(109,A1:A12)",
        "=SUBTOTAL(103,C1:C12)",
        "=1+SUBTOTAL(109,B1:B12)",
        "=E2*2+E4",
        "=SUM(A1:A12)",
    ];
    for (row, formula) in (1..).zip(formulas) {
        model.set_user_input(0, row, 5, formula).unwrap();
    }
    model
        .set_user_input(1, 1, 1, "=SUBTOTAL(109,Sheet1!B1:B12)*2")
        .unwrap();
    for row in 1..=5 {
        model.set_user_input(1, row, 3, &row.to_string()).unwrap();
    }
    model
        .set_user_input(1, 1, 4, "=SUBTOTAL(109,C1:C5)")
        .unwrap();
    model
        .add_conditional_formatting(
            0,
            "G1:G3",
            CfRuleInput::Formula {
                formula: "=SUBTOTAL(109,$A$1:$A$12)>60".to_string(),
                format: red(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model
        .add_conditional_formatting(
            0,
            "A1:A12",
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "=SUBTOTAL(109,$A$1:$A$12)/8".to_string(),
                formula2: None,
                format: red(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model
        .add_conditional_formatting(
            1,
            "G1:G3",
            CfRuleInput::Formula {
                formula: "=SUBTOTAL(109,Sheet1!$A$1:$A$12)>60".to_string(),
                format: red(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model
}

fn snapshot(model: &UserModel) -> Vec<String> {
    let model = model.get_model();
    let mut seen = Vec::new();
    for sheet in 0..2 {
        for row in 1..=13 {
            for column in 1..=7 {
                let value = model.get_cell_value_by_index(sheet, row, column).unwrap();
                let style = model
                    .get_extended_style_for_cell(sheet, row, column)
                    .unwrap();
                seen.push(format!("{sheet}!{row},{column}: {value:?} {style:?}"));
            }
        }
    }
    seen
}

fn evaluated_from_scratch(model: &UserModel) -> UserModel<'static> {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    fresh
}

fn filter(model: &mut UserModel, rows: &[i32]) {
    model.begin_edit_group().unwrap();
    model
        .set_auto_filter(0, Some(filter_hiding(rows.to_vec())))
        .unwrap();
    let hidden: Vec<(i32, bool)> = rows.iter().map(|row| (*row, true)).collect();
    model.set_scattered_rows_hidden(0, &hidden).unwrap();
    model.end_edit_group().unwrap();
}

fn unfilter(model: &mut UserModel) {
    let rows = model
        .get_auto_filter(0)
        .unwrap()
        .unwrap()
        .filtered_rows
        .clone();
    model.begin_edit_group().unwrap();
    model.set_auto_filter(0, None).unwrap();
    let shown: Vec<(i32, bool)> = rows.iter().map(|row| (*row, false)).collect();
    model.set_scattered_rows_hidden(0, &shown).unwrap();
    model.end_edit_group().unwrap();
}

#[test]
fn showing_and_hiding_rows_gives_the_results_of_a_full_evaluation() {
    let steps: Vec<(&str, fn(&mut UserModel))> = vec![
        ("hide by hand", |m| {
            m.set_scattered_rows_hidden(0, &[(2, true), (5, true), (9, true)])
                .unwrap();
        }),
        ("filter", |m| filter(m, &[3, 4, 11])),
        ("hide in bulk", |m| {
            m.set_rows_hidden_in_bulk(0, 6, 8, true).unwrap()
        }),
        ("show a filtered row", |m| {
            m.set_rows_hidden(0, 3, 3, false).unwrap()
        }),
        ("undo", |m| m.undo().unwrap()),
        ("undo", |m| m.undo().unwrap()),
        ("redo", |m| m.redo().unwrap()),
        ("edit a hidden row", |m| {
            m.set_user_input(0, 2, 1, "100").unwrap()
        }),
        // One evaluation indexes the new formula and evaluates it for the hidden row.
        ("write a SUBTOTAL and hide a row at once", |m| {
            m.begin_edit_group().unwrap();
            m.set_user_input(0, 7, 5, "=SUBTOTAL(109,A1:A12)").unwrap();
            m.set_rows_hidden(0, 10, 10, true).unwrap();
            m.end_edit_group().unwrap();
        }),
        ("clear the filter", unfilter),
        ("undo", |m| m.undo().unwrap()),
        ("show everything", |m| {
            m.set_rows_hidden_in_bulk(0, 1, 12, false).unwrap();
        }),
        ("undo", |m| m.undo().unwrap()),
        ("redo", |m| m.redo().unwrap()),
        ("undo", |m| m.undo().unwrap()),
        ("undo", |m| m.undo().unwrap()),
        ("undo", |m| m.undo().unwrap()),
        ("hide on the other sheet", |m| {
            m.set_rows_hidden(1, 2, 2, true).unwrap()
        }),
        ("edit a cell no rule reads", |m| {
            m.set_user_input(1, 10, 6, "7").unwrap()
        }),
        ("hide the first row", |m| {
            m.set_rows_hidden(0, 1, 1, true).unwrap()
        }),
    ];
    let mut model = workbook_with_subtotals();
    let start = snapshot(&model);
    for (step, change) in steps {
        let before = snapshot(&model);
        change(&mut model);
        assert_eq!(
            model.get_model().last_recalculation(),
            Recalculation::Incremental,
            "{step}"
        );
        let now = snapshot(&model);
        assert_eq!(now, snapshot(&evaluated_from_scratch(&model)), "{step}");
        if step != "redo" && step != "undo" {
            assert_ne!(now, before, "{step} changes a SUBTOTAL");
        }
    }
    assert_ne!(
        snapshot(&model),
        start,
        "rows are still hidden and filtered"
    );
}
