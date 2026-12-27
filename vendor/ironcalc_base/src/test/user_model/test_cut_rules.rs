#![allow(clippy::unwrap_used, clippy::panic)]

// What Excel makes of the conditional formats of the cells it cuts, and of those that read them.

use crate::cf_types::{CfRule, CfRuleInput};
use crate::test::user_model::util::new_empty_user_model;
use crate::types::Dxf;
use crate::UserModel;

type Block = (i32, i32, i32, i32);

fn two_sheets() -> UserModel<'static> {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    for row in 1..=5 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
        model.set_user_input(0, row, 2, &row.to_string()).unwrap();
    }
    model
}

fn add_rule(model: &mut UserModel, sheet: u32, range: &str, formula: &str) {
    let rule = CfRuleInput::Formula {
        formula: formula.to_string(),
        format: Dxf::default(),
        stop_if_true: false,
    };
    model
        .add_conditional_formatting(sheet, range, rule)
        .unwrap();
}

fn cut(model: &mut UserModel, area: Block, (sheet, row, column): (u32, i32, i32)) {
    model.set_selected_sheet(0).unwrap();
    model.set_selected_cell(area.0, area.1).unwrap();
    model
        .set_selected_range(area.0, area.1, area.2, area.3)
        .unwrap();
    let copied = model.copy_to_clipboard().unwrap();
    model.set_selected_sheet(sheet).unwrap();
    model.set_selected_cell(row, column).unwrap();
    model
        .paste_from_clipboard(0, area, &copied.data, true)
        .unwrap();
}

// The rule that wins over the others last.
fn rules(model: &UserModel, sheet: u32) -> Vec<(String, String)> {
    let mut list = model.get_conditional_formatting_list(sheet).unwrap();
    list.sort_by_key(|rule| rule.priority);
    list.into_iter()
        .map(|rule| match rule.cf_rule {
            CfRule::Formula { formula, .. } => (rule.range, formula),
            _ => panic!("expected a formula rule"),
        })
        .collect()
}

fn assert_rules(model: &UserModel, sheet: u32, expected: &[(&str, &str)]) {
    let found = rules(model, sheet);
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(range, formula)| (range.as_str(), formula.as_str()))
        .collect();
    assert_eq!(found, expected, "sheet {sheet}");
}

#[test]
fn the_cells_cut_to_another_sheet_take_the_rule_with_them() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=B1>2");
    cut(&mut model, (2, 1, 3, 1), (1, 2, 3));
    let moved = |model: &UserModel| {
        assert_rules(model, 0, &[("A1 A4:A5", "=B1>2")]);
        assert_rules(model, 1, &[("C2:C3", "=D2>2")]);
    };
    moved(&model);
    model.undo().unwrap();
    assert_rules(&model, 0, &[("A1:A5", "=B1>2")]);
    assert_rules(&model, 1, &[]);
    model.redo().unwrap();
    moved(&model);
}

#[test]
fn a_rule_cut_whole_to_another_sheet_reads_that_sheet() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>$Z$1");
    add_rule(&mut model, 0, "B1:B5", "=B1>1");
    add_rule(&mut model, 0, "A1:A5", "=A1>$A$2");
    cut(&mut model, (1, 1, 5, 1), (1, 1, 3));
    assert_rules(&model, 0, &[("B1:B5", "=B1>1")]);
    assert_rules(&model, 1, &[("C1:C5", "=C1>$Z$1"), ("C1:C5", "=C1>$A$2")]);
    model.undo().unwrap();
    let before = [
        ("A1:A5", "=A1>$Z$1"),
        ("B1:B5", "=B1>1"),
        ("A1:A5", "=A1>$A$2"),
    ];
    assert_rules(&model, 0, &before);
    assert_rules(&model, 1, &[]);
}

#[test]
fn the_rule_left_behind_follows_the_cell_it_reads() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>$A$2");
    cut(&mut model, (2, 1, 3, 1), (1, 2, 3));
    assert_rules(&model, 0, &[("A1 A4:A5", "=A1>Sheet2!$C$2")]);
    assert_rules(&model, 1, &[("C2:C3", "=C2>$A$2")]);
}

#[test]
fn a_rule_reads_a_cell_cut_to_another_sheet() {
    let mut model = two_sheets();
    model.set_user_input(0, 1, 26, "3").unwrap();
    add_rule(&mut model, 0, "A1:A5", "=A1>$Z$1");
    add_rule(&mut model, 1, "A1:A5", "=A1>Sheet1!$Z$1");
    cut(&mut model, (1, 26, 1, 26), (1, 2, 2));
    assert_rules(&model, 0, &[("A1:A5", "=A1>Sheet2!$B$2")]);
    assert_rules(&model, 1, &[("A1:A5", "=A1>Sheet2!$B$2")]);
}

#[test]
fn a_cut_in_one_sheet_keeps_one_rule_over_all_its_cells() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>2");
    cut(&mut model, (2, 1, 3, 1), (0, 2, 3));
    assert_rules(&model, 0, &[("A1 A4:A5 C2:C3", "=A1>2")]);
    model.undo().unwrap();
    assert_rules(&model, 0, &[("A1:A5", "=A1>2")]);

    cut(&mut model, (2, 1, 3, 1), (0, 4, 1));
    assert_rules(&model, 0, &[("A1 A4:A5", "=A1>2")]);
}

#[test]
fn a_rule_cut_in_one_sheet_follows_the_cells_it_reads() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>$A$2");
    cut(&mut model, (2, 1, 3, 1), (0, 2, 3));
    assert_rules(&model, 0, &[("A1 A4:A5 C2:C3", "=A1>$C$2")]);
    model.undo().unwrap();
    cut(&mut model, (1, 1, 5, 1), (0, 1, 3));
    assert_rules(&model, 0, &[("C1:C5", "=C1>$C$2")]);

    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>$Z$1");
    cut(&mut model, (1, 1, 5, 26), (0, 11, 1));
    assert_rules(&model, 0, &[("A11:A15", "=A11>$Z$11")]);
    model.undo().unwrap();
    cut(&mut model, (1, 1, 5, 26), (1, 11, 1));
    assert_rules(&model, 0, &[]);
    assert_rules(&model, 1, &[("A11:A15", "=A11>$Z$1")]);
}

// Its formulas are read from the corner of the box around its cells, also when it has no cell there.
#[test]
fn a_rule_that_loses_a_corner_reads_the_same_cells() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:B5", "=A1>2");
    cut(&mut model, (1, 1, 1, 1), (1, 1, 1));
    assert_rules(&model, 0, &[("B1 A2:B5", "=A1>2")]);
    assert_rules(&model, 1, &[("A1", "=A1>2")]);
}

// Deliberate Excel quirk: the other cells of the rule follow too, though what they read stays.
#[test]
fn a_rule_follows_the_cell_its_first_cell_reads() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "B1:B5", "=A1>2");
    cut(&mut model, (1, 1, 2, 1), (1, 1, 1));
    assert_rules(&model, 0, &[("B1:B5", "=Sheet2!A1>2")]);
}

#[test]
fn the_rules_that_land_win_and_take_the_cells_from_the_ones_there() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>1");
    add_rule(&mut model, 0, "A1:A5", "=A1>0");
    add_rule(&mut model, 1, "C1:C5", "=C1>0");
    add_rule(&mut model, 1, "C2:C3", "=C2>7");
    cut(&mut model, (2, 1, 3, 1), (1, 2, 3));
    let after = [
        ("C1 C4:C5", "=C1>0"),
        ("C2:C3", "=C2>1"),
        ("C2:C3", "=C2>0"),
    ];
    assert_rules(&model, 1, &after);
    model.undo().unwrap();
    assert_rules(&model, 1, &[("C1:C5", "=C1>0"), ("C2:C3", "=C2>7")]);
    model.redo().unwrap();
    assert_rules(&model, 1, &after);
}

#[test]
fn a_rule_for_each_cell_of_a_long_column_takes_only_their_cells() {
    let mut model = two_sheets();
    for row in 1..=300 {
        add_rule(&mut model, 0, &format!("A{row}"), "=TRUE");
    }
    add_rule(&mut model, 1, "A1:A500", "=FALSE");
    add_rule(&mut model, 1, "M1:M500", "=FALSE");
    cut(&mut model, (1, 1, 300, 13), (1, 1, 1));
    let there = rules(&model, 1);
    assert_eq!(there.len(), 302);
    let there: Vec<&str> = there.iter().map(|(range, _)| range.as_str()).collect();
    assert_eq!(there[..3], ["A301:A500", "M1:M500", "A1"]);
}

#[test]
fn a_range_with_a_part_that_does_not_read_as_cells_is_kept() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5 C:C", "=A1>2");
    cut(&mut model, (2, 1, 2, 1), (1, 1, 1));
    assert_rules(&model, 0, &[("A1:A5 C:C", "=A1>2")]);
}

#[test]
fn a_rule_that_loses_its_first_cell_is_read_from_the_next_one() {
    let mut model = two_sheets();
    add_rule(&mut model, 0, "A1:A5", "=A1>2");
    cut(&mut model, (1, 1, 2, 1), (1, 1, 1));
    assert_rules(&model, 0, &[("A3:A5", "=A3>2")]);
    assert_rules(&model, 1, &[("A1:A2", "=A1>2")]);
}

#[test]
fn the_rule_where_a_cut_lands_keeps_its_cells() {
    let mut model = two_sheets();
    add_rule(&mut model, 1, "C1:C5", "=C1>9");
    cut(&mut model, (2, 1, 3, 1), (1, 2, 3));
    assert_rules(&model, 0, &[]);
    assert_rules(&model, 1, &[("C1:C5", "=C1>9")]);
}
