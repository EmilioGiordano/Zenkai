use crate::cf_types::ValueOperator;
use crate::kept_bytes::kept_by;
use crate::test::util::new_empty_model;
use crate::types::Workbook;
use crate::{Model, UserModel};

use super::incremental::cell_is;

const ROWS: i32 = 200;

// A rule that formats the whole of A1:A200, and the least budget it fits in.
fn book_and_budget() -> (Workbook, u64) {
    let mut model = new_empty_model();
    for row in 1..=ROWS {
        model.set_user_input(0, row, 1, "1".to_string()).unwrap();
    }
    let positive = cell_is(ValueOperator::GreaterThan, "0", None);
    model
        .add_conditional_formatting(0, &format!("A1:A{ROWS}"), positive)
        .unwrap();
    let mut model = Model::from_workbook_within(model.workbook, "en", u64::MAX).unwrap();
    model.evaluate_opened().unwrap();
    let rules = (model.cf_room.used() * 6).div_ceil(5);
    let budget = kept_by(&model.workbook).bytes + rules;
    (model.workbook, budget)
}

fn opened<'a>(book: Workbook, budget: u64) -> Model<'a> {
    let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
    model.evaluate_opened().unwrap();
    assert_eq!(model.conditional_formatting_rules_left_out(), 0);
    model
}

fn inputs(columns: std::ops::RangeInclusive<i32>, value: &str) -> Vec<(i32, i32, String)> {
    let cells = columns.flat_map(|column| (1..=ROWS).map(move |row| (row, column)));
    cells
        .map(|(row, column)| (row, column, value.to_string()))
        .collect()
}

#[test]
fn a_large_paste_takes_from_the_memory_of_the_rules_and_one_cell_counts_nothing() {
    let (book, budget) = book_and_budget();
    let mut model = UserModel::from_model(opened(book, budget));
    model.evaluate();
    model.set_user_input(0, 1, 9, "1").unwrap();
    assert_eq!(model.conditional_formatting_rules_left_out(), 0);
    model.set_user_inputs(0, inputs(3..=5, "1")).unwrap();
    assert_eq!(model.conditional_formatting_rules_left_out(), 1);
}

#[test]
fn a_cell_that_many_read_counts_as_one_written() {
    let (book, _) = book_and_budget();
    let mut model = UserModel::from_model(opened(book, u64::MAX));
    model.evaluate();
    model.set_user_inputs(0, inputs(2..=2, "=$A$1")).unwrap();
    assert_eq!(model.get_model().cf_room.written_cells(), 0);
    model.set_user_input(0, 1, 1, "2").unwrap();
    assert_eq!(model.get_model().cf_room.written_cells(), 1);
}

#[test]
fn a_filled_sheet_takes_from_the_memory_of_the_rules_until_it_is_deleted() {
    let (book, budget) = book_and_budget();
    // For what another sheet takes without cells.
    let mut model = opened(book, budget + 2000);
    model.new_sheet();
    model.evaluate();
    assert_eq!(model.conditional_formatting_rules_left_out(), 0);
    for (row, column, value) in inputs(1..=3, "1") {
        model.set_user_input(1, row, column, value).unwrap();
    }
    model.evaluate();
    assert_eq!(model.conditional_formatting_rules_left_out(), 1);
    model.delete_sheet(1).unwrap();
    model.evaluate();
    assert_eq!(model.conditional_formatting_rules_left_out(), 0);
}

#[test]
fn the_steps_to_undo_take_from_the_memory_of_the_rules() {
    let (book, budget) = book_and_budget();
    let mut model = UserModel::from_model(opened(book, budget + 2000));
    model.evaluate();
    let before = kept_by(&model.get_model().workbook).bytes;
    let mut steps = 0;
    while model.conditional_formatting_rules_left_out() == 0 {
        steps += 1;
        assert!(steps < 100, "{} bytes to undo", model.history_bytes());
        let value = if steps % 2 == 0 { "1" } else { "2" };
        model.set_user_inputs(0, inputs(1..=1, value)).unwrap();
    }
    assert_eq!(kept_by(&model.get_model().workbook).bytes, before);
    assert!(model.history_bytes() > 1000);
}
