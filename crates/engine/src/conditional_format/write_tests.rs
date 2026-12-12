#![allow(clippy::unwrap_used)]

use zenkai_types::{CellPos, Range, SheetId};

use super::*;
use crate::workbook::Engine;

const SHEET: SheetId = SheetId(0);

fn areas(sqref: &str) -> Vec<Range> {
    areas::parse_sqref(sqref).unwrap()
}

fn column_a(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|v| vec![v.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn rule_passes(book: &Workbook) -> u64 {
    book.model.get_model().conditional_formatting_evaluations()
}

// Twenty rules inside A1:A3 and ten reaching past it, all different so none is refused.
fn many_rules() -> Workbook {
    let mut book = column_a(&["1", "2", "3", "4"]);
    for value in 0..30 {
        let sqref = if value < 20 { "A1:A3" } else { "A1:A9" };
        let rule = HighlightRule::GreaterThan(value.to_string());
        book.add_highlight_rule(SHEET, &areas(sqref), &rule, Preset::LightRedFill)
            .unwrap();
    }
    book
}

#[test]
fn clearing_many_rules_evaluates_the_rules_once() {
    let mut book = many_rules();
    let before = rule_passes(&book);
    let cleared = book.clear_rules(SHEET, &areas("A1:A3")).unwrap();
    assert_eq!((cleared.removed, cleared.trimmed), (20, 10));
    assert_eq!(rule_passes(&book), before + 1);
}

#[test]
fn adding_a_rule_evaluates_the_rules_once() {
    let mut book = many_rules();
    let before = rule_passes(&book);
    let rule = HighlightRule::LessThan("9".to_string());
    let added = book
        .add_highlight_rule(SHEET, &areas("A1:A4"), &rule, Preset::RedText)
        .unwrap();
    assert_eq!(added, RuleAdded::Added);
    assert_eq!(rule_passes(&book), before + 1);
}
