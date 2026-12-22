#![allow(clippy::unwrap_used, clippy::panic)]

// What Excel 2021 does to the formulas and names that read the cells a cut lands on, or a
// range it takes part of.

use crate::cf_types::{CfRule, CfRuleInput};
use crate::test::user_model::util::new_empty_user_model;
use crate::types::Dxf;
use crate::UserModel;

type Block = ((i32, i32), (i32, i32));

fn cut(
    model: &mut UserModel,
    ((first_row, first_column), (last_row, last_column)): Block,
    (sheet, row, column): (u32, i32, i32),
) {
    model.set_selected_sheet(0).unwrap();
    model.set_selected_cell(first_row, first_column).unwrap();
    model
        .set_selected_range(first_row, first_column, last_row, last_column)
        .unwrap();
    let copied = model.copy_to_clipboard().unwrap();
    model.set_selected_sheet(sheet).unwrap();
    model.set_selected_cell(row, column).unwrap();
    let range = (first_row, first_column, last_row, last_column);
    model
        .paste_from_clipboard(0, range, &copied.data, true)
        .unwrap();
}

fn content(model: &UserModel, sheet: u32, row: i32, column: i32) -> String {
    model.get_cell_content(sheet, row, column).unwrap()
}

const FIRST_READER: i32 = 20;
const READER_COLUMN: i32 = 10;

const READERS: [&str; 15] = [
    "SUM(A1:B3)",
    "SUM(A1:B5)",
    "SUM(B1:B3)",
    "SUM(B1:B5)",
    "SUM(B2:B5)",
    "SUM(A1:A5)",
    "SUM(A2:B2)",
    "B2",
    "SUM(B1:D3)",
    "SUM(A1:D3)",
    "SUM(B:B)",
    "SUM(1:3)",
    "SUM(A:B)",
    "SUM(D1:D9)",
    "SUM(C1:D3)",
];

// 1 to 5 in A1:A5, 10 to 50 in B1:B5, the readers in column J and a name for B1:B3.
fn model_with_readers<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, &(row * 10).to_string())
            .unwrap();
    }
    for (row, reader) in (FIRST_READER..).zip(READERS) {
        model
            .set_user_input(0, row, READER_COLUMN, &format!("={reader}"))
            .unwrap();
    }
    model
        .new_defined_name("block", None, "Sheet1!$B$1:$B$3")
        .unwrap();
    model
}

fn readers(model: &UserModel) -> Vec<String> {
    (FIRST_READER..)
        .zip(READERS)
        .map(|(row, _)| content(model, 0, row, READER_COLUMN))
        .collect()
}

fn name(model: &UserModel) -> String {
    model.get_defined_name_list()[0].2.clone()
}

// Every reader stays as it was but those in `changed`, and undo and redo follow.
fn assert_cut(from: Block, to: (i32, i32), changed: &[(&str, &str)], name_after: &str) {
    let mut model = model_with_readers();
    let before = readers(&model);
    let expected: Vec<String> = READERS
        .iter()
        .map(|reader| {
            let after = changed.iter().find(|(read, _)| read == reader);
            format!("={}", after.map_or(*reader, |(_, after)| after))
        })
        .collect();
    cut(&mut model, from, (0, to.0, to.1));
    assert_eq!(readers(&model), expected);
    assert_eq!(name(&model), name_after);
    model.undo().unwrap();
    assert_eq!(readers(&model), before);
    assert_eq!(name(&model), "Sheet1!$B$1:$B$3");
    model.redo().unwrap();
    assert_eq!(readers(&model), expected);
    assert_eq!(name(&model), name_after);
}

#[test]
fn a1_a3_onto_b1() {
    assert_cut(
        ((1, 1), (3, 1)),
        (1, 2),
        &[
            ("SUM(A1:B3)", "SUM(B1:B3)"),
            ("SUM(B1:B3)", "SUM(#REF!)"),
            ("SUM(B2:B5)", "SUM(B4:B5)"),
            ("SUM(A2:B2)", "SUM(B2:B2)"),
            ("B2", "#REF!"),
            ("SUM(A1:D3)", "SUM(B1:D3)"),
        ],
        "#REF!",
    );
}

#[test]
fn a1_a3_onto_a2() {
    assert_cut(
        ((1, 1), (3, 1)),
        (2, 1),
        &[("SUM(A1:A5)", "SUM(A2:A5)")],
        "Sheet1!$B$1:$B$3",
    );
}

#[test]
fn a1_a3_onto_d1() {
    assert_cut(
        ((1, 1), (3, 1)),
        (1, 4),
        &[("SUM(A1:D3)", "SUM(B1:D3)")],
        "Sheet1!$B$1:$B$3",
    );
}

#[test]
fn a1_a2_onto_d1() {
    assert_cut(((1, 1), (2, 1)), (1, 4), &[], "Sheet1!$B$1:$B$3");
}

#[test]
fn a3_a5_onto_a7() {
    assert_cut(
        ((3, 1), (5, 1)),
        (7, 1),
        &[("SUM(A1:A5)", "SUM(A1:A9)")],
        "Sheet1!$B$1:$B$3",
    );
}

#[test]
fn a1_b2_onto_d4() {
    assert_cut(
        ((1, 1), (2, 2)),
        (4, 4),
        &[("SUM(A2:B2)", "SUM(D5:E5)"), ("B2", "E5")],
        "Sheet1!$B$1:$B$3",
    );
}

#[test]
fn a_name_follows_the_cut_of_one_edge() {
    let mut model = model_with_readers();
    cut(&mut model, ((3, 2), (3, 2)), (0, 6, 2));
    assert_eq!(name(&model), "Sheet1!$B$1:$B$6");
    model.undo().unwrap();
    assert_eq!(name(&model), "Sheet1!$B$1:$B$3");
}

#[test]
fn a_formula_that_reads_a_lost_name_shows_the_error() {
    let mut model = model_with_readers();
    model.set_user_input(0, 1, 8, "=SUM(block)").unwrap();
    let shown = |model: &UserModel| model.get_formatted_cell_value(0, 1, 8).unwrap();
    cut(&mut model, ((1, 1), (3, 1)), (0, 1, 2));
    assert_eq!(shown(&model), "#REF!");
    model.undo().unwrap();
    assert_eq!(shown(&model), "60");
    model.redo().unwrap();
    assert_eq!(shown(&model), "#REF!");
}

#[test]
fn a_range_keeps_its_absolute_ends_when_one_moves() {
    let mut model = model_with_readers();
    model.set_user_input(0, 1, 8, "=SUM(A$1:$A5)").unwrap();
    cut(&mut model, ((3, 1), (5, 1)), (0, 7, 1));
    assert_eq!(content(&model, 0, 1, 8), "=SUM(A$1:$A9)");
}

#[test]
fn a_formula_that_is_cut_loses_the_cell_it_lands_on() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "3").unwrap();
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    cut(&mut model, ((1, 2), (1, 2)), (0, 1, 1));
    assert_eq!(content(&model, 0, 1, 1), "=#REF!*2");
    assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "#REF!");
    model.undo().unwrap();
    assert_eq!(content(&model, 0, 1, 1), "3");
    assert_eq!(content(&model, 0, 1, 2), "=A1*2");
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "6");
}

#[test]
fn a_formula_that_is_cut_loses_a_cell_in_the_language_of_the_model() {
    let mut model = UserModel::new_empty("model", "es", "UTC", "es").unwrap();
    model.set_user_input(0, 1, 1, "3").unwrap();
    model.set_user_input(0, 1, 2, "=A1*2").unwrap();
    model.set_user_input(0, 1, 3, "=A1+1").unwrap();
    cut(&mut model, ((1, 2), (1, 2)), (0, 1, 1));
    let check = |model: &UserModel, column: i32, typed: &str| {
        assert_eq!(content(model, 0, 1, column), typed);
        let shown = model.get_formatted_cell_value(0, 1, column).unwrap();
        assert_eq!(shown, "#¡REF!");
    };
    check(&model, 1, "=#¡REF!*2");
    check(&model, 3, "=#¡REF!+1");
    // The formula reads back as it was written.
    cut(&mut model, ((1, 1), (1, 1)), (0, 5, 5));
    assert_eq!(content(&model, 0, 5, 5), "=#¡REF!*2");
}

#[test]
fn a_cut_to_another_sheet_overwrites_the_cells_of_that_sheet_alone() {
    let mut model = model_with_readers();
    model.new_sheet().unwrap();
    model.set_selected_sheet(0).unwrap();
    for (row, typed) in [(1, "=Sheet2!B2"), (2, "=SUM(Sheet2!B3:B9)"), (3, "=B2")] {
        model.set_user_input(0, row, 8, typed).unwrap();
    }
    model.set_user_input(1, 1, 8, "=SUM(B3:B9)+B2").unwrap();
    cut(&mut model, ((1, 1), (3, 1)), (1, 2, 2));
    assert_eq!(content(&model, 1, 1, 8), "=SUM(B5:B9)+#REF!");
    let read: Vec<String> = (1..=3).map(|row| content(&model, 0, row, 8)).collect();
    assert_eq!(read, ["=#REF!", "=SUM(Sheet2!B5:B9)", "=B2"]);
    // The edge that left for the other sheet is lost to the range.
    assert_eq!(content(&model, 0, 25, READER_COLUMN), "=SUM(A4:A5)");
    model.undo().unwrap();
    let read: Vec<String> = (1..=3).map(|row| content(&model, 0, row, 8)).collect();
    assert_eq!(read, ["=Sheet2!B2", "=SUM(Sheet2!B3:B9)", "=B2"]);
}

// Deliberate: the formula is read once per cell of the rule, and a cut that lands on what one
// of them reads must not break it for all.
#[test]
fn a_conditional_format_keeps_reading_cells_that_are_overwritten() {
    let mut model = model_with_readers();
    model
        .add_conditional_formatting(
            0,
            "B1:B3",
            CfRuleInput::Formula {
                formula: "=$A1+SUM($A$1:$A$5)>2".to_string(),
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
    cut(&mut model, ((1, 2), (3, 2)), (0, 1, 1));
    let list = model.get_conditional_formatting_list(0).unwrap();
    let CfRule::Formula { formula, .. } = &list[0].cf_rule else {
        panic!("expected a formula rule");
    };
    assert_eq!(formula, "=$A1+SUM($A$1:$A$5)>2");
}
