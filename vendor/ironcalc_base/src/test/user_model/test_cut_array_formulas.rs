#![allow(clippy::unwrap_used, clippy::panic)]

// What Excel 2021 does when array formulas are cut, and when a paste lands on them.

use crate::expressions::types::Area;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{ArrayKind, Cell, DefinedName};
use crate::UserModel;

const REFUSED: &str = "Cannot write in a cell that is part of an array formula";

type Block = ((i32, i32), (i32, i32));

const C1_C3: Block = ((1, 3), (3, 3));

fn paste(
    model: &mut UserModel,
    ((first_row, first_column), (last_row, last_column)): Block,
    (sheet, row, column): (u32, i32, i32),
    is_cut: bool,
) -> Result<(), String> {
    model.set_selected_sheet(0)?;
    model.set_selected_cell(first_row, first_column)?;
    model.set_selected_range(first_row, first_column, last_row, last_column)?;
    let copied = model.copy_to_clipboard()?;
    model.set_selected_sheet(sheet)?;
    model.set_selected_cell(row, column)?;
    let range = (first_row, first_column, last_row, last_column);
    model.paste_from_clipboard(0, range, &copied.data, is_cut)
}

fn content(model: &UserModel, sheet: u32, row: i32, column: i32) -> String {
    model.get_cell_content(sheet, row, column).unwrap()
}

fn shown(model: &UserModel, sheet: u32, rows: [i32; 3], column: i32) -> [String; 3] {
    rows.map(|row| model.get_formatted_cell_value(sheet, row, column).unwrap())
}

fn cells(model: &UserModel) -> Vec<(u32, i32, i32, Cell)> {
    (0u32..)
        .zip(&model.model.workbook.worksheets)
        .flat_map(|(sheet, worksheet)| {
            worksheet
                .sheet_data
                .iter()
                .map(move |(row, column, cell)| (sheet, row, column, cell.clone()))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn array_at(model: &UserModel, sheet: u32, row: i32, column: i32) -> Option<(ArrayKind, i32, i32)> {
    match model
        .model
        .workbook
        .worksheet(sheet)
        .unwrap()
        .cell(row, column)
    {
        Some(Cell::ArrayFormula(array)) => Some((array.kind.clone(), array.r.0, array.r.1)),
        _ => None,
    }
}

// 1 to 5 in A1:A5 and 10 to 50 in B1:B5.
fn model_with_numbers<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model.set_selected_sheet(0).unwrap();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, &(row * 10).to_string())
            .unwrap();
    }
    model
}

// The numbers, `=A1:A3*2` as an array of C1:C3, and H1 reading it.
fn model_with_array<'a>() -> UserModel<'a> {
    let mut model = model_with_numbers();
    model
        .set_user_array_formula(0, 1, 3, 1, 3, "=A1:A3*2")
        .unwrap();
    model.set_user_input(0, 1, 8, "=SUM(C1:C3)").unwrap();
    model
}

// Cuts, checks what `moved` checks, and that undo and redo give back the exact cells.
fn assert_cut_moves(
    mut model: UserModel,
    from: Block,
    to: (u32, i32, i32),
    moved: impl Fn(&UserModel),
) {
    let before = cells(&model);
    paste(&mut model, from, to, true).unwrap();
    moved(&model);
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    moved(&model);
    assert_eq!(cells(&model), after);
}

#[test]
fn a_cut_moves_a_whole_array_formula() {
    assert_cut_moves(model_with_array(), C1_C3, (0, 1, 5), |model| {
        assert_eq!(array_at(model, 0, 1, 5), Some((ArrayKind::Cse, 1, 3)));
        assert_eq!(content(model, 0, 1, 5), "=A1:A3*2");
        assert_eq!(shown(model, 0, [1, 2, 3], 5), ["2", "4", "6"]);
        assert_eq!(shown(model, 0, [1, 2, 3], 3), ["", "", ""]);
        assert_eq!(content(model, 0, 1, 8), "=SUM(E1:E3)");
        assert_eq!(shown(model, 0, [1, 2, 3], 8), ["12", "", ""]);
    });
}

#[test]
fn a_cut_moves_an_array_formula_onto_part_of_itself() {
    assert_cut_moves(model_with_array(), C1_C3, (0, 2, 3), |model| {
        assert_eq!(array_at(model, 0, 1, 3), None);
        assert_eq!(array_at(model, 0, 2, 3), Some((ArrayKind::Cse, 1, 3)));
        assert_eq!(content(model, 0, 2, 3), "=A1:A3*2");
        assert_eq!(shown(model, 0, [2, 3, 4], 3), ["2", "4", "6"]);
        assert_eq!(content(model, 0, 1, 3), "");
        assert_eq!(content(model, 0, 1, 8), "=SUM(C2:C4)");
    });
}

#[test]
fn a_cut_moves_an_array_formula_with_the_cells_it_reads() {
    let a1_c3 = ((1, 1), (3, 3));
    assert_cut_moves(model_with_array(), a1_c3, (0, 1, 5), |model| {
        assert_eq!(array_at(model, 0, 1, 7), Some((ArrayKind::Cse, 1, 3)));
        assert_eq!(content(model, 0, 1, 7), "=E1:E3*2");
        assert_eq!(shown(model, 0, [1, 2, 3], 7), ["2", "4", "6"]);
    });
    assert_cut_moves(model_with_array(), a1_c3, (0, 2, 2), |model| {
        assert_eq!(array_at(model, 0, 2, 4), Some((ArrayKind::Cse, 1, 3)));
        assert_eq!(content(model, 0, 2, 4), "=B2:B4*2");
        assert_eq!(shown(model, 0, [2, 3, 4], 4), ["2", "4", "6"]);
        assert_eq!(shown(model, 0, [2, 3, 4], 3), ["10", "20", "30"]);
    });
}

#[test]
fn a_cut_moves_an_array_formula_to_another_sheet() {
    assert_cut_moves(model_with_array(), C1_C3, (1, 1, 1), |model| {
        assert_eq!(array_at(model, 1, 1, 1), Some((ArrayKind::Cse, 1, 3)));
        assert_eq!(content(model, 1, 1, 1), "=Sheet1!A1:A3*2");
        assert_eq!(shown(model, 1, [1, 2, 3], 1), ["2", "4", "6"]);
        assert_eq!(content(model, 0, 1, 3), "");
        assert_eq!(content(model, 0, 1, 8), "=SUM(Sheet2!A1:A3)");
    });
}

#[test]
fn a_cut_keeps_an_array_formula_of_one_cell_an_array() {
    let mut model = model_with_numbers();
    model
        .set_user_array_formula(0, 1, 3, 1, 1, "=SUM(A1:A3*2)")
        .unwrap();
    assert_cut_moves(model, ((1, 3), (1, 3)), (0, 1, 5), |model| {
        assert_eq!(array_at(model, 0, 1, 5), Some((ArrayKind::Cse, 1, 1)));
        assert_eq!(content(model, 0, 1, 5), "=SUM(A1:A3*2)");
        assert_eq!(shown(model, 0, [1, 2, 3], 5), ["12", "", ""]);
        assert_eq!(array_at(model, 0, 1, 3), None);
    });
}

#[test]
fn a_paste_replaces_a_whole_array_formula() {
    for is_cut in [true, false] {
        let mut model = model_with_array();
        let before = cells(&model);
        paste(&mut model, ((1, 2), (3, 2)), (0, 1, 3), is_cut).unwrap();
        let check = |model: &UserModel| {
            assert_eq!(array_at(model, 0, 1, 3), None);
            assert_eq!(content(model, 0, 1, 3), "10");
            assert_eq!(shown(model, 0, [1, 2, 3], 3), ["10", "20", "30"]);
        };
        check(&model);
        let after = cells(&model);
        model.undo().unwrap();
        assert_eq!(cells(&model), before);
        model.redo().unwrap();
        check(&model);
        assert_eq!(cells(&model), after);
    }
}

#[test]
fn pasted_text_replaces_a_whole_array_formula() {
    let mut model = model_with_array();
    let before = cells(&model);
    let c1 = Area {
        sheet: 0,
        row: 1,
        column: 3,
        width: 1,
        height: 1,
    };
    model.set_selected_cell(1, 3).unwrap();
    model.paste_csv_string(&c1, "7\n8\n9").unwrap();
    let after = cells(&model);
    model.undo().unwrap();
    assert_eq!(cells(&model), before);
    model.redo().unwrap();
    assert_eq!(shown(&model, 0, [1, 2, 3], 3), ["7", "8", "9"]);
    assert_eq!(cells(&model), after);
}

// Refused before anything is written, and without a step to undo.
fn assert_refused(from: Block, to: (u32, i32, i32), is_cut: bool) {
    let mut model = model_with_array();
    let before = cells(&model);
    assert_eq!(
        paste(&mut model, from, to, is_cut),
        Err(REFUSED.to_string()),
        "{from:?} to {to:?}"
    );
    assert_eq!(cells(&model), before);
    assert_eq!(content(&model, 0, 1, 8), "=SUM(C1:C3)");
    model.undo().unwrap();
    assert_eq!(content(&model, 0, 1, 8), "");
}

#[test]
fn a_cut_of_part_of_an_array_formula_is_refused() {
    for from in [
        ((1, 3), (2, 3)),
        ((1, 3), (1, 3)),
        ((2, 3), (3, 3)),
        ((1, 1), (2, 3)),
    ] {
        assert_refused(from, (0, 1, 5), true);
        assert_refused(from, (1, 1, 1), true);
    }
}

#[test]
fn a_paste_over_part_of_an_array_formula_is_refused() {
    for is_cut in [true, false] {
        assert_refused(((5, 1), (5, 1)), (0, 2, 3), is_cut);
        assert_refused(((1, 1), (2, 2)), (0, 1, 3), is_cut);
        assert_refused(((4, 1), (5, 2)), (0, 3, 2), is_cut);
    }
}

#[test]
fn text_pasted_over_part_of_an_array_formula_is_refused() {
    let mut model = model_with_array();
    let before = cells(&model);
    let b2 = Area {
        sheet: 0,
        row: 2,
        column: 2,
        width: 1,
        height: 1,
    };
    assert_eq!(
        model.paste_csv_string(&b2, "7\t8"),
        Err(REFUSED.to_string())
    );
    assert_eq!(cells(&model), before);
}

// `=A1:A3*2` spilling from C1, and H1 reading the spill.
fn model_with_spill<'a>() -> UserModel<'a> {
    let mut model = model_with_numbers();
    model.set_user_input(0, 1, 3, "=A1:A3*2").unwrap();
    model.set_user_input(0, 1, 8, "=SUM(C1#)").unwrap();
    model
}

#[test]
fn a_cut_moves_a_dynamic_formula_with_its_first_cell() {
    for from in [((1, 3), (1, 3)), C1_C3] {
        assert_cut_moves(model_with_spill(), from, (0, 1, 5), |model| {
            assert_eq!(array_at(model, 0, 1, 5), Some((ArrayKind::Dynamic, 1, 3)));
            assert_eq!(content(model, 0, 1, 5), "=A1:A3*2");
            assert_eq!(shown(model, 0, [1, 2, 3], 5), ["2", "4", "6"]);
            assert_eq!(shown(model, 0, [1, 2, 3], 3), ["", "", ""]);
            assert_eq!(content(model, 0, 1, 8), "=SUM(E1#)");
        });
    }
}

#[test]
fn a_cut_moves_a_dynamic_formula_onto_its_own_spill() {
    for from in [((1, 3), (1, 3)), C1_C3] {
        assert_cut_moves(model_with_spill(), from, (0, 2, 3), |model| {
            assert_eq!(array_at(model, 0, 2, 3), Some((ArrayKind::Dynamic, 1, 3)));
            assert_eq!(content(model, 0, 2, 3), "=A1:A3*2");
            assert_eq!(shown(model, 0, [2, 3, 4], 3), ["2", "4", "6"]);
            assert_eq!(content(model, 0, 1, 3), "");
            assert_eq!(content(model, 0, 1, 8), "=SUM(C2#)");
        });
    }
}

#[test]
fn a_cut_of_spilled_cells_alone_moves_nothing() {
    assert_cut_moves(model_with_spill(), ((2, 3), (3, 3)), (0, 1, 5), |model| {
        assert_eq!(content(model, 0, 1, 3), "=A1:A3*2");
        assert_eq!(shown(model, 0, [1, 2, 3], 3), ["2", "4", "6"]);
        assert_eq!(shown(model, 0, [1, 2, 3], 5), ["", "", ""]);
        assert_eq!(content(model, 0, 1, 8), "=SUM(C1#)");
    });
}

#[test]
fn a_cut_is_followed_by_a_name_this_engine_would_not_accept() {
    let mut model = model_with_array();
    model.model.workbook.defined_names.push(DefinedName {
        name: "Área".to_string(),
        formula: "Sheet1!$A$1".to_string(),
        sheet_id: None,
        attributes: Vec::new(),
    });
    paste(&mut model, ((1, 1), (1, 1)), (0, 1, 5), true).unwrap();
    let formula = |model: &UserModel| model.model.workbook.defined_names[0].formula.clone();
    assert_eq!(formula(&model), "Sheet1!$E$1");
    model.undo().unwrap();
    assert_eq!(formula(&model), "Sheet1!$A$1");
}

#[test]
fn a_paste_that_fails_half_way_leaves_the_workbook_as_it_was() {
    let mut model = model_with_array();
    // The name of a sheet that is not there cannot follow the cut, which fails at the end.
    for (name, sheet_id) in [("good", None), ("lost", Some(99))] {
        model.model.workbook.defined_names.push(DefinedName {
            name: name.to_string(),
            formula: "Sheet1!$A$1".to_string(),
            sheet_id,
            attributes: Vec::new(),
        });
    }
    let before = cells(&model);
    let names = model.model.workbook.defined_names.clone();
    assert!(paste(&mut model, ((1, 1), (3, 3)), (0, 2, 2), true).is_err());
    assert_eq!(cells(&model), before);
    assert_eq!(model.model.workbook.defined_names, names);
    model.undo().unwrap();
    assert_eq!(content(&model, 0, 1, 8), "");
}

#[test]
fn a_paste_that_cannot_be_selected_or_holds_other_cells_writes_nothing() {
    let mut model = model_with_array();
    let before = cells(&model);
    model.set_selected_cell(1, 1).unwrap();
    model.set_selected_range(1, 1, 3, 1).unwrap();
    let copied = model.copy_to_clipboard().unwrap();

    // Cells the range does not name.
    model.set_selected_cell(1, 5).unwrap();
    for range in [(1, 1, 2, 1), (1, 2, 3, 2)] {
        assert!(model
            .paste_from_clipboard(0, range, &copied.data, false)
            .is_err());
        assert_eq!(cells(&model), before);
    }
    // The active cell is no corner of the area that would be selected.
    model.set_selected_cell(5, 5).unwrap();
    model.set_selected_range(1, 5, 5, 5).unwrap();
    assert!(model
        .paste_from_clipboard(0, (1, 1, 3, 1), &copied.data, false)
        .is_err());
    let e1 = Area {
        sheet: 0,
        row: 1,
        column: 5,
        width: 1,
        height: 1,
    };
    assert!(model.paste_csv_string(&e1, "7\n8").is_err());
    assert_eq!(cells(&model), before);
}
