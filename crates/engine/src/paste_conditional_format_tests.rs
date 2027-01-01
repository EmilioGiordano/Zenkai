use ironcalc::base::cf_types::{CfRule, CfRuleInput, Cfvo, ColorScaleThreshold};
use ironcalc::base::types::Color;
use zenkai_types::{CellPos, Range, SheetId};

use crate::paste_special::{Blanks, Orientation, PasteContent};
use crate::workbook::{Copied, Engine, Workbook};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn add_scale(book: &mut Workbook, cells: &str, low: &str) -> CfRule {
    let input = CfRuleInput::ColorScale {
        thresholds: vec![
            ColorScaleThreshold {
                cfvo: Cfvo::Min,
                color: Color::Rgb(low.to_string()),
            },
            ColorScaleThreshold {
                cfvo: Cfvo::Max,
                color: Color::Rgb("#00FF00".to_string()),
            },
        ],
    };
    book.model
        .add_conditional_formatting(SHEET.0, cells, input)
        .unwrap();
    book.model
        .get_conditional_formatting_list(SHEET.0)
        .unwrap()
        .into_iter()
        .find(|cf| cf.range == cells)
        .unwrap()
        .cf_rule
}

fn sorted(mut rules: Vec<(String, CfRule)>) -> Vec<(String, CfRule)> {
    rules.sort_by_key(|(range, rule)| format!("{range} {rule:?}"));
    rules
}

fn rules(book: &Workbook) -> Vec<(String, CfRule)> {
    sorted(
        book.model
            .get_conditional_formatting_list(SHEET.0)
            .unwrap()
            .into_iter()
            .map(|cf| (cf.range, cf.cf_rule))
            .collect(),
    )
}

fn expected(rules: &[(&str, &CfRule)]) -> Vec<(String, CfRule)> {
    sorted(
        rules
            .iter()
            .map(|(range, rule)| (range.to_string(), (*rule).clone()))
            .collect(),
    )
}

// A CSV asks before a save by what is counted, and a rule on plain cells was counted nowhere.
#[test]
fn a_rule_pasted_from_another_workbook_counts_as_formatting() {
    let mut source = Workbook::new_empty().unwrap();
    source.set_input(SHEET, pos("A1"), "1").unwrap();
    let plain = source.copy(SHEET, range("A1")).unwrap();
    add_scale(&mut source, "A1", "#FF0000");
    let with_rule = source.copy(SHEET, range("A1")).unwrap();

    let mut book = Workbook::new_empty().unwrap();
    book.paste(SHEET, pos("B2"), &plain, false).unwrap();
    assert_eq!(book.format_edits().other, 0);

    book.paste(SHEET, pos("B2"), &with_rule, false).unwrap();
    assert_eq!(rules(&book).len(), 1);
    assert_eq!(book.format_edits().other, 1);
}

fn paste_all(book: &mut Workbook, copied: &Copied, target: &str) {
    book.paste_special(
        SHEET,
        range(target),
        copied,
        PasteContent::All,
        Orientation::AsCopied,
        Blanks::Paste,
    )
    .unwrap();
}

#[test]
fn one_cell_pasted_over_cells_around_itself_gives_each_cell_its_rule_once() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "5").unwrap();
    let red = add_scale(&mut book, "A1", "#FF0000");
    let copied = book.copy(SHEET, range("A1")).unwrap();

    paste_all(&mut book, &copied, "A1:A3");

    assert_eq!(
        rules(&book),
        expected(&[("A1", &red), ("A2", &red), ("A3", &red)])
    );
}

#[test]
fn a_block_tiled_over_its_own_source_copies_the_rules_it_had_when_copied() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "1").unwrap();
    book.set_input(SHEET, pos("A2"), "2").unwrap();
    let red = add_scale(&mut book, "A1", "#FF0000");
    let blue = add_scale(&mut book, "A2", "#0000FF");
    let before = rules(&book);
    let copied = book.copy(SHEET, range("A1:A2")).unwrap();

    paste_all(&mut book, &copied, "A2:A5");

    let pasted = rules(&book);
    assert_eq!(
        pasted,
        expected(&[
            ("A1", &red),
            ("A2", &blue),
            ("A2", &red),
            ("A3", &blue),
            ("A4", &red),
            ("A5", &blue),
        ])
    );
    book.undo().unwrap();
    assert_eq!(rules(&book), before);
    book.redo().unwrap();
    assert_eq!(rules(&book), pasted);
}

#[test]
fn a_copy_pasted_after_another_takes_the_rules_its_source_had_when_copied() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), "1").unwrap();
    book.set_input(SHEET, pos("A3"), "3").unwrap();
    let red = add_scale(&mut book, "A1", "#FF0000");
    let blue = add_scale(&mut book, "A3", "#0000FF");
    let first = book.copy(SHEET, range("A1")).unwrap();
    let second = book.copy(SHEET, range("A3")).unwrap();

    book.paste(SHEET, pos("A3"), &first, false).unwrap();
    book.paste(SHEET, pos("A4"), &second, false).unwrap();

    assert_eq!(
        rules(&book),
        expected(&[("A1", &red), ("A3", &blue), ("A3", &red), ("A4", &blue)])
    );
}
