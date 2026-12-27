#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use crate::test::util::new_empty_model;
use crate::types::Cell;
use crate::Model;

// Strings 0 and 1 are equal, and so are 2 and 3.
fn model() -> Model<'static> {
    let mut model = new_empty_model();
    model.workbook.shared_strings = ["a", "a", "b", "b", "c"].map(String::from).to_vec();
    let mut model = Model::from_workbook(model.workbook, "en").unwrap();
    model.keep_apart_strings_with_fonts(&BTreeSet::from([1, 2, 3]));
    model
}

fn typed(model: &mut Model, row: i32, text: &str) -> i32 {
    model.set_user_input(0, row, 1, text.to_string()).unwrap();
    match model.workbook.worksheet(0).unwrap().cell(row, 1) {
        Some(Cell::SharedString { si, .. }) => *si,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_typed_text_shares_no_string_with_fonts() {
    let mut model = model();
    assert_eq!(typed(&mut model, 1, "a"), 0);
    assert_eq!(typed(&mut model, 2, "b"), 5);
    assert_eq!(typed(&mut model, 3, "b"), 5);
    assert_eq!(typed(&mut model, 4, "c"), 4);
    assert_eq!(model.workbook.shared_strings.len(), 6);
}

#[test]
fn a_cell_given_its_own_text_keeps_its_string() {
    let mut model = model();
    let sheet = model.workbook.worksheet_mut(0).unwrap();
    sheet.set_cell_with_string(1, 1, 3, 0).unwrap();
    assert_eq!(typed(&mut model, 1, "b"), 3);
    assert_eq!(typed(&mut model, 1, "c"), 4);
    assert_eq!(typed(&mut model, 1, "b"), 5);
}
