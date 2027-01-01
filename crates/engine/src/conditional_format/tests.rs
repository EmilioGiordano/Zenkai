#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};

use ironcalc::base::cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold};
use ironcalc::base::types::{BorderItem, BorderStyle, Color, Dxf, DxfBorder, DxfBorderSide};
use ironcalc::base::{Model, UserModel};
use proptest::prelude::*;
use rust_xlsxwriter::{
    ConditionalFormat3ColorScale, ConditionalFormatCell, ConditionalFormatCellRule,
    ConditionalFormatDataBar, ConditionalFormatFormula, ConditionalFormatTop,
    ConditionalFormatTopRule, Format,
};
use zenkai_types::{CellPos, ColIdx, Range, Rgb, RowIdx, SheetId, StyleChange};

use super::*;
use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::saved::SavedSlot;
use crate::sheet_settings::Carried;
use crate::workbook::{Engine, evaluated_user_model};

const SHEET: SheetId = SheetId(0);
const LIGHT_RED: Option<Rgb> = Some(Rgb(0xFF_C7_CE));

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn areas(sqref: &str) -> Vec<Range> {
    areas::parse_sqref(sqref).unwrap()
}

fn column_a(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|v| vec![v.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn text(value: &str) -> String {
    value.to_string()
}

fn add(book: &mut Workbook, sqref: &str, rule: HighlightRule) -> RuleAdded {
    book.add_highlight_rule(SHEET, &areas(sqref), &rule, Preset::LightRedFill, || false)
        .unwrap()
}

fn filled(book: &Workbook, a1: &str) -> bool {
    book.shown_style(SHEET, pos(a1)).unwrap().fill == LIGHT_RED
}

fn preview_cells(
    book: &mut Workbook,
    sqref: &str,
    rule: &HighlightRule,
    shown: Range,
) -> Vec<(CellPos, CellStyle)> {
    let preview = book
        .preview_highlight_rule(SHEET, &areas(sqref), rule, Preset::LightRedFill, shown)
        .unwrap();
    match preview {
        RulePreview::Cells(cells) => cells,
        RulePreview::TooManyCells => panic!("the preview was skipped"),
    }
}

fn stored_rules(book: &Workbook) -> String {
    let sheet = &book.model.get_model().workbook.worksheets[0];
    format!("{:?}", sheet.conditional_formatting)
}

#[test]
fn greater_than_puts_text_above_every_number() {
    let mut book = column_a(&["Name", "5", "50", ""]);
    add(&mut book, "A1:A4", HighlightRule::GreaterThan(text("10")));
    // Deliberate: Excel compares text as greater than any number, so a header is formatted.
    assert!(filled(&book, "A1"));
    assert!(!filled(&book, "A2"));
    assert!(filled(&book, "A3"));
    assert!(!filled(&book, "A4"), "a blank is 0, below 10");
}

#[test]
fn less_than_counts_blanks_as_zero_down_a_whole_column() {
    let mut book = column_a(&["Name", "5", "50"]);
    add(&mut book, "A:A", HighlightRule::LessThan(text("10")));
    // Deliberate: Excel reads an empty cell as 0, so every blank of the column is formatted.
    assert!(!filled(&book, "A1"), "text is above every number");
    assert!(filled(&book, "A2"));
    assert!(!filled(&book, "A3"));
    assert!(filled(&book, "A4"));
    assert!(filled(&book, "A1048576"));
    assert!(!filled(&book, "B4"));
}

#[test]
fn between_includes_both_ends_in_either_order() {
    let mut book = column_a(&["2", "3", "4", "5", "6"]);
    add(
        &mut book,
        "A1:A5",
        HighlightRule::Between(text("5"), text("3")),
    );
    let shown: Vec<bool> = ["A1", "A2", "A3", "A4", "A5"]
        .iter()
        .map(|a1| filled(&book, a1))
        .collect();
    assert_eq!(shown, [false, true, true, true, false]);
}

#[test]
fn equal_to_compares_text_without_case() {
    let mut book = column_a(&["Apple", "apple pie", "APPLE", "0"]);
    add(&mut book, "A1:A5", HighlightRule::EqualTo(text("apple")));
    assert!(filled(&book, "A1") && filled(&book, "A3"));
    assert!(!filled(&book, "A2") && !filled(&book, "A4") && !filled(&book, "A5"));
}

#[test]
fn equal_to_zero_formats_blanks() {
    let mut book = column_a(&["0", "1"]);
    add(&mut book, "A1:A3", HighlightRule::EqualTo(text("0")));
    // Deliberate: a blank equals 0 in Excel's comparison.
    assert!(filled(&book, "A1") && filled(&book, "A3"));
    assert!(!filled(&book, "A2"));
}

#[test]
fn text_that_contains_ignores_case_and_reads_numbers_as_text() {
    let mut book = column_a(&["North", "south", "1234", "=1/0", ""]);
    add(&mut book, "A1:A5", HighlightRule::TextContains(text("OR")));
    add(&mut book, "A1:A5", HighlightRule::TextContains(text("23")));
    assert!(filled(&book, "A1"));
    assert!(!filled(&book, "A2"));
    // Deliberate: Excel's SEARCH reads 1234 as the text "1234".
    assert!(filled(&book, "A3"));
    assert!(!filled(&book, "A4"), "an error contains nothing");
    assert!(!filled(&book, "A5"));
}

#[test]
fn text_that_contains_a_reference_searches_for_its_value() {
    let mut book = column_a(&["ab", "cd", "abc"]);
    book.set_input(SHEET, pos("B1"), "b").unwrap();
    add(
        &mut book,
        "A1:A3",
        HighlightRule::TextContains(text("=$B$1")),
    );
    assert!(filled(&book, "A1") && filled(&book, "A3"));
    assert!(!filled(&book, "A2"));

    book.set_input(SHEET, pos("B1"), "d").unwrap();
    assert!(!filled(&book, "A1") && filled(&book, "A2"));
}

#[test]
fn duplicates_are_counted_across_every_area() {
    let mut book = column_a(&["x", "y", "", "x"]);
    book.set_inputs(SHEET, pos("C1"), &[vec![text("Y")], vec![text("z")]])
        .unwrap();
    add(
        &mut book,
        "A1:A3 C1:C2",
        HighlightRule::Duplicates(Repeats::Duplicate),
    );
    // Deliberate: "y" in A and "Y" in C are one value counted across the two areas; A4 is
    // outside the selection, so A1's "x" is unique there.
    assert!(filled(&book, "A2") && filled(&book, "C1"));
    assert!(!filled(&book, "A1") && !filled(&book, "C2"));
    assert!(
        !filled(&book, "A3"),
        "a blank is neither duplicate nor unique"
    );

    let mut book = column_a(&["x", "y", "", "x"]);
    add(
        &mut book,
        "A1:A4",
        HighlightRule::Duplicates(Repeats::Unique),
    );
    assert!(filled(&book, "A2"));
    assert!(!filled(&book, "A1") && !filled(&book, "A3") && !filled(&book, "A4"));
}

#[test]
fn each_preset_draws_excels_format() {
    let expected = [
        (Some(0xFF_C7_CE), Some(0x9C_00_06), false),
        (Some(0xFF_EB_9C), Some(0x9C_57_00), false),
        (Some(0xC6_EF_CE), Some(0x00_61_00), false),
        (Some(0xFF_C7_CE), None, false),
        (None, Some(0x9C_00_06), false),
        (None, None, true),
    ];
    for (preset, (fill, font, border)) in Preset::ALL.into_iter().zip(expected) {
        let mut book = column_a(&["1"]);
        let rule = HighlightRule::GreaterThan(text("0"));
        book.add_highlight_rule(SHEET, &areas("A1"), &rule, preset, || false)
            .unwrap();
        let style = book.shown_style(SHEET, pos("A1")).unwrap();
        assert_eq!(style.fill, fill.map(Rgb), "{preset:?}");
        assert_eq!(style.font_color.filter(|_| font.is_some()), font.map(Rgb));
        assert_eq!(style.border_top && style.border_left, border, "{preset:?}");
        let colour = style.border_colors;
        assert_eq!(
            [colour.top, colour.left, colour.bottom, colour.right],
            [border.then_some(Rgb(0x9C_00_06)); 4],
            "{preset:?}"
        );
        assert!(
            book.cell(SHEET, pos("A1")).style.fill.is_none(),
            "own style"
        );
    }
}

#[test]
fn a_cell_no_rule_formats_shows_its_own_style() {
    let mut book = column_a(&["1"]);
    let a1 = Range::single(pos("A1"));
    book.apply_style(SHEET, a1, StyleChange::Fill(Some(Rgb(0xFF_EE_AA))))
        .unwrap();
    let own = book.cell(SHEET, pos("A1")).style;
    assert_eq!(own.fill, Some(Rgb(0xFF_EE_AA)));
    assert_eq!(book.shown_style(SHEET, pos("A1")).unwrap(), own);
    assert_eq!(book.rule_style(SHEET, pos("A1")).unwrap(), None);
}

#[test]
fn a_rules_border_is_not_replaced_by_a_darker_neighbour_side() {
    let mut book = column_a(&["1"]);
    let black: ironcalc::base::BorderArea = serde_json::from_value(serde_json::json!({
        "item": { "style": "thin", "color": "#000000" },
        "type": "All",
    }))
    .unwrap();
    book.model
        .set_area_with_border(
            &crate::workbook::area(SHEET, Range::single(pos("B1"))),
            &black,
        )
        .unwrap();
    book.add_highlight_rule(
        SHEET,
        &areas("A1"),
        &HighlightRule::GreaterThan(text("0")),
        Preset::RedBorder,
        || false,
    )
    .unwrap();
    let shown = book.shown_style(SHEET, pos("A1")).unwrap();
    assert_eq!(shown.border_colors.right, Some(Rgb(0x9C_00_06)));
}

#[test]
fn a_side_a_rule_leaves_alone_shows_as_it_did() {
    let mut book = column_a(&["1"]);
    for (cell, color) in [("A1", "#808080"), ("B1", "#000000")] {
        let line: ironcalc::base::BorderArea = serde_json::from_value(serde_json::json!({
            "item": { "style": "thin", "color": color },
            "type": "All",
        }))
        .unwrap();
        book.model
            .set_area_with_border(
                &crate::workbook::area(SHEET, Range::single(pos(cell))),
                &line,
            )
            .unwrap();
    }
    let before = book.shown_style(SHEET, pos("A1")).unwrap().border_colors;
    let red_left = Dxf {
        border: Some(DxfBorder {
            left: Some(DxfBorderSide::Line(BorderItem {
                style: BorderStyle::Thin,
                color: Color::Rgb("#FF0000".to_string()),
            })),
            ..DxfBorder::default()
        }),
        ..Dxf::default()
    };
    let rule = CfRuleInput::Formula {
        formula: "A1=1".to_string(),
        format: red_left,
        stop_if_true: false,
    };
    book.model
        .add_conditional_formatting(SHEET.0, "A1", rule)
        .unwrap();
    let shown = book.shown_style(SHEET, pos("A1")).unwrap().border_colors;
    assert_eq!(shown.left, Some(Rgb(0xFF_00_00)));
    assert_eq!(
        [shown.right, shown.top, shown.bottom],
        [before.right, before.top, before.bottom]
    );
}

// B2 has the value 1 and a green box, and nothing else does.
fn green_box_with_rule(format: DxfBorder) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("B2"), "1").unwrap();
    let green: ironcalc::base::BorderArea = serde_json::from_value(serde_json::json!({
        "item": { "style": "thin", "color": "#00FF00" },
        "type": "All",
    }))
    .unwrap();
    let cell = crate::workbook::area(SHEET, Range::single(pos("B2")));
    book.model.set_area_with_border(&cell, &green).unwrap();
    let rule = CfRuleInput::Formula {
        formula: "B2=1".to_string(),
        format: Dxf {
            border: Some(format),
            ..Dxf::default()
        },
        stop_if_true: false,
    };
    book.model
        .add_conditional_formatting(SHEET.0, "B2", rule)
        .unwrap();
    book
}

// The left, right, top and bottom of B2, as it shows them and as the cells around it do.
fn sides_of_b2(book: &Workbook) -> [[Option<Rgb>; 4]; 2] {
    let of = |cell: &str| book.shown_style(SHEET, pos(cell)).unwrap().border_colors;
    let own = of("B2");
    [
        [own.left, own.right, own.top, own.bottom],
        [of("A2").right, of("C2").left, of("B1").bottom, of("B3").top],
    ]
}

#[test]
fn a_side_a_rule_takes_away_is_not_shown_by_the_next_cell() {
    let green = Some(Rgb(0x00_FF_00));
    let empty = Some(DxfBorderSide::Empty);
    let mut book = green_box_with_rule(DxfBorder {
        left: empty.clone(),
        right: empty.clone(),
        top: empty.clone(),
        bottom: empty,
    });
    assert_eq!(sides_of_b2(&book), [[None; 4]; 2]);
    book.set_input(SHEET, pos("B2"), "2").unwrap();
    assert_eq!(sides_of_b2(&book), [[green; 4]; 2]);
}

#[test]
fn a_side_a_rule_sets_is_shown_by_the_next_cell_too() {
    let green = Some(Rgb(0x00_FF_00));
    let red = Some(Rgb(0xFF_00_00));
    let book = green_box_with_rule(DxfBorder {
        left: Some(DxfBorderSide::Line(BorderItem {
            style: BorderStyle::Thin,
            color: Color::Rgb("#FF0000".to_string()),
        })),
        right: Some(DxfBorderSide::Empty),
        ..DxfBorder::default()
    });
    assert_eq!(sides_of_b2(&book), [[red, None, green, green]; 2]);
}

#[test]
fn a_cell_a_rule_formats_has_the_style_it_shows() {
    let mut book = column_a(&["1", "20"]);
    add(&mut book, "A1:A2", HighlightRule::GreaterThan(text("10")));
    let shown = book.shown_style(SHEET, pos("A2")).unwrap();
    assert_eq!(shown.fill, LIGHT_RED);
    assert_eq!(book.rule_style(SHEET, pos("A2")).unwrap(), Some(shown));
    assert_eq!(book.rule_style(SHEET, pos("A1")).unwrap(), None);
}

#[test]
fn a_style_that_cannot_be_read_is_an_error_not_a_default() {
    let book = column_a(&["1"]);
    assert!(matches!(
        book.shown_style(SheetId(9), pos("A1")),
        Err(EngineError::UnknownSheet(SheetId(9)))
    ));
    assert!(matches!(
        book.rule_style(SheetId(9), pos("A1")),
        Err(EngineError::UnknownSheet(SheetId(9)))
    ));

    let mut model = Model::new_empty("Book1", "en", "UTC", "en").unwrap();
    let past_the_formats = i32::try_from(model.workbook.styles.cell_xfs.len()).unwrap();
    let worksheet = model.workbook.worksheet_mut(0).unwrap();
    worksheet.set_cell_style(1, 1, past_the_formats).unwrap();
    let book = evaluated_user_model(
        UserModel::from_model(model),
        Carried::default(),
        SavedSlot::default(),
        Vec::new(),
    );
    assert!(matches!(
        book.shown_style(SHEET, pos("A1")),
        Err(EngineError::UnreadableStyle { .. })
    ));
    // No rule formats the cell, so its style is not read at all.
    assert_eq!(book.rule_style(SHEET, pos("A1")).unwrap(), None);
}

#[test]
fn a_rule_already_on_the_sheet_is_not_added_again() {
    let mut book = column_a(&["1", "20"]);
    let rule = HighlightRule::GreaterThan(text("10"));
    assert_eq!(add(&mut book, "A1:A2", rule.clone()), RuleAdded::Added);
    let once = stored_rules(&book);
    assert_eq!(
        add(&mut book, "A1:A2", rule.clone()),
        RuleAdded::AlreadyThere
    );
    assert_eq!(stored_rules(&book), once);
    assert_eq!(add(&mut book, "A1:A3", rule.clone()), RuleAdded::Added);
    let other = book
        .add_highlight_rule(SHEET, &areas("A1:A2"), &rule, Preset::RedText, || false)
        .unwrap();
    assert_eq!(other, RuleAdded::Added);
}

#[test]
fn adding_a_rule_is_one_undo_step() {
    let mut book = column_a(&["1", "20"]);
    let before = stored_rules(&book);
    add(&mut book, "A:A", HighlightRule::GreaterThan(text("10")));
    let after = stored_rules(&book);
    assert!(filled(&book, "A2"));
    book.undo().unwrap();
    assert_eq!(stored_rules(&book), before);
    assert!(!filled(&book, "A2"));
    book.redo().unwrap();
    assert_eq!(stored_rules(&book), after);
    assert!(filled(&book, "A2"));
}

#[test]
fn a_preview_stores_nothing_and_draws_the_rule_on_top() {
    let mut book = column_a(&["1", "20", "", "30"]);
    let red_text = HighlightRule::GreaterThan(text("0"));
    book.add_highlight_rule(SHEET, &areas("A1:A4"), &red_text, Preset::RedText, || false)
        .unwrap();
    let before = stored_rules(&book);
    let can_undo = book.model.can_undo();
    let rule = HighlightRule::LessThan(text("25"));
    let shown = Range::new(pos("A1"), pos("C3"));
    let preview = preview_cells(&mut book, "A:A", &rule, shown);
    let cells: Vec<CellPos> = preview.iter().map(|(at, _)| *at).collect();
    assert_eq!(cells, [pos("A1"), pos("A2"), pos("A3")]);
    let (_, style) = &preview[1];
    assert_eq!(style.fill, LIGHT_RED);
    assert_eq!(
        style.font_color,
        Some(Rgb(0x9C_00_06)),
        "the older rule shows under"
    );
    assert_eq!(stored_rules(&book), before);
    assert_eq!(book.model.can_undo(), can_undo);
    assert!(!filled(&book, "A3"));

    let too_big = Range::new(pos("A1"), pos("ZZ1000"));
    assert!(
        book.preview_highlight_rule(SHEET, &areas("A:A"), &rule, Preset::RedText, too_big)
            .is_err()
    );
}

#[test]
fn a_duplicate_preview_finds_what_the_stored_rule_formats() {
    let shown = Range::new(pos("A1"), pos("C12"));
    for repeats in [Repeats::Duplicate, Repeats::Unique] {
        let mut book = column_a(&["x", "y", "", "X", "z"]);
        book.set_input(SHEET, pos("C9"), "y").unwrap();
        let rule = HighlightRule::Duplicates(repeats);
        let previewed: Vec<CellPos> = preview_cells(&mut book, "A:C", &rule, shown)
            .into_iter()
            .map(|(at, _)| at)
            .collect();
        assert!(
            preview_cells(&mut book, "E:E", &rule, shown).is_empty(),
            "no used cell"
        );
        add(&mut book, "A:C", rule);
        let formatted: Vec<CellPos> = shown
            .positions()
            .filter(|at| filled(&book, &at.to_string()))
            .collect();
        assert_eq!(previewed, formatted, "{repeats:?}");
        assert!(!previewed.is_empty());
    }
}

#[test]
fn a_duplicate_preview_past_its_cells_is_skipped() {
    let mut book = column_a(&["x", "x"]);
    let last = MAX_DUPLICATE_PREVIEW_CELLS;
    book.set_input(SHEET, pos(&format!("B{last}")), "x")
        .unwrap();
    let rule = HighlightRule::Duplicates(Repeats::Duplicate);
    let shown = Range::new(pos("A1"), pos("B10"));
    let cells = preview_cells(&mut book, "A:A", &rule, shown);
    assert_eq!(cells.len(), 2, "exactly the cap is still previewed");
    let skipped = book
        .preview_highlight_rule(SHEET, &areas("A:B"), &rule, Preset::RedText, shown)
        .unwrap();
    assert_eq!(skipped, RulePreview::TooManyCells);
    let past = format!("A1:A{} C1", last + 1);
    book.set_input(SHEET, pos(&format!("A{}", last + 1)), "x")
        .unwrap();
    let skipped = book
        .preview_highlight_rule(SHEET, &areas(&past), &rule, Preset::RedText, shown)
        .unwrap();
    assert_eq!(skipped, RulePreview::TooManyCells);
    let rule = HighlightRule::EqualTo(text("x"));
    let cells = preview_cells(&mut book, "A:B", &rule, shown);
    assert_eq!(cells.len(), 2, "other rules read only the shown cells");
}

#[test]
fn values_that_make_no_rule_are_refused_by_field() {
    let mut book = column_a(&["1"]);
    let selection = areas("A1:A5");
    let refusal = |book: &mut Workbook, rule: HighlightRule| {
        book.highlight_rule_refusal(SHEET, &selection, &rule)
            .unwrap()
    };
    assert_eq!(
        refusal(&mut book, HighlightRule::Between(text("1"), text("=SUM("))),
        Some(ValueRefused {
            field: ValueField::Second,
            problem: ValueProblem::NotAFormula
        })
    );
    assert_eq!(
        refusal(&mut book, HighlightRule::EqualTo(text(""))),
        Some(ValueRefused {
            field: ValueField::First,
            problem: ValueProblem::Empty
        })
    );
    assert_eq!(
        refusal(&mut book, HighlightRule::TextContains("x".repeat(256))),
        Some(ValueRefused {
            field: ValueField::First,
            problem: ValueProblem::TooLong
        })
    );
    assert_eq!(
        refusal(&mut book, HighlightRule::GreaterThan(text("=$A$1"))),
        None
    );
    let before = stored_rules(&book);
    let rule = HighlightRule::GreaterThan(text("=SUM("));
    assert!(
        book.add_highlight_rule(SHEET, &selection, &rule, Preset::RedText, || false)
            .is_err()
    );
    assert_eq!(stored_rules(&book), before);
}

#[test]
fn a_rule_formula_with_text_left_over_is_refused() {
    let mut book = column_a(&["1"]);
    let selection = areas("A1:A5");
    for typed in ["=$A$1)", "=$A$1;2", "=$A$1 $A$2"] {
        let rule = HighlightRule::GreaterThan(text(typed));
        assert_eq!(
            book.highlight_rule_refusal(SHEET, &selection, &rule)
                .unwrap(),
            Some(ValueRefused {
                field: ValueField::First,
                problem: ValueProblem::NotAFormula
            }),
            "{typed}"
        );
    }
}

#[test]
fn refusal_mirrors_every_add_time_check() {
    let mut book = column_a(&["1"]);
    let rule = HighlightRule::GreaterThan(text("1"));
    let empty: Vec<Range> = Vec::new();
    assert!(book.highlight_rule_refusal(SHEET, &empty, &rule).is_err());
    assert!(
        book.add_highlight_rule(SHEET, &empty, &rule, Preset::RedText, || false)
            .is_err()
    );
    let many: Vec<Range> = (0..=super::areas::MAX_AREAS)
        .map(|row| Range::single(pos(&format!("A{}", row * 2 + 1))))
        .collect();
    assert!(book.highlight_rule_refusal(SHEET, &many, &rule).is_err());
    assert!(
        book.add_highlight_rule(SHEET, &many, &rule, Preset::RedText, || false)
            .is_err()
    );
    assert!(
        book.highlight_rule_refusal(SheetId(9), &areas("A1"), &rule)
            .is_err()
    );
    assert!(
        book.add_highlight_rule(SheetId(9), &areas("A1"), &rule, Preset::RedText, || false)
            .is_err()
    );
    assert_eq!(
        book.highlight_rule_refusal(SHEET, &areas("A1"), &rule)
            .unwrap(),
        None
    );
}

#[test]
fn an_identical_range_in_another_order_is_already_there() {
    let mut book = column_a(&["1", "20"]);
    let rule = HighlightRule::GreaterThan(text("10"));
    assert_eq!(add(&mut book, "A1:A2", rule.clone()), RuleAdded::Added);
    let reordered = vec![
        Range::parse_a1("A2").unwrap(),
        Range::parse_a1("A1").unwrap(),
    ];
    assert_eq!(
        book.add_highlight_rule(SHEET, &reordered, &rule, Preset::LightRedFill, || false)
            .unwrap(),
        RuleAdded::AlreadyThere
    );
    assert_eq!(stored_rules(&book).matches("A1:A2").count(), 1);
}

#[test]
fn a_range_too_split_to_compare_is_an_error_only_for_the_same_rule() {
    let mut book = column_a(&["1", "20"]);
    add(&mut book, "A1:C1", HighlightRule::GreaterThan(text("10")));
    // Taking column B out splits each of these strips in two, past the areas a range may be
    // cut into.
    let strips: Vec<String> = (0..16_384)
        .map(|strip| format!("A{row}:C{row}", row = 2 * strip + 1))
        .collect();
    let sheet = SHEET.0;
    book.model
        .edit_keeping_cells(|model| {
            model.set_conditional_formatting_range(sheet, 0, &strips.join(" "))
        })
        .unwrap();
    let before = stored_rules(&book);
    let same = book.add_highlight_rule(
        SHEET,
        &areas("B1:B32768"),
        &HighlightRule::GreaterThan(text("10")),
        Preset::LightRedFill,
        || false,
    );
    assert!(same.is_err());
    assert_eq!(stored_rules(&book), before);
    let other = add(
        &mut book,
        "B1:B32768",
        HighlightRule::GreaterThan(text("11")),
    );
    assert_eq!(other, RuleAdded::Added);
}

#[test]
fn clearing_overlapping_areas_counts_the_disjoint_selection() {
    let mut book = column_a(&["1", "2"]);
    add(&mut book, "A1:A2", HighlightRule::GreaterThan(text("0")));
    let overlapping = vec![
        Range::parse_a1("A1:A2").unwrap(),
        Range::parse_a1("A1:A2").unwrap(),
    ];
    let cleared = book.clear_rules(SHEET, &overlapping, || false).unwrap();
    assert_eq!((cleared.removed, cleared.trimmed), (1, 0));
    assert!(!filled(&book, "A1"));
}

#[test]
fn clearing_many_overlapping_areas_is_not_refused_on_their_raw_count() {
    let mut book = column_a(&["1", "2"]);
    add(&mut book, "A1:A2", HighlightRule::GreaterThan(text("0")));
    let repeated = vec![Range::parse_a1("A1:A2").unwrap(); super::areas::MAX_AREAS + 1];
    let cleared = book.clear_rules(SHEET, &repeated, || false).unwrap();
    assert_eq!((cleared.removed, cleared.trimmed), (1, 0));
}

fn color_scale() -> CfRuleInput {
    let threshold = |cfvo, hex: &str| ColorScaleThreshold {
        cfvo,
        color: Color::Rgb(hex.to_string()),
    };
    CfRuleInput::ColorScale {
        thresholds: vec![
            threshold(Cfvo::Min, "#FF0000"),
            threshold(Cfvo::Max, "#00FF00"),
        ],
    }
}

#[test]
fn clearing_removes_rules_inside_and_trims_rules_reaching_out() {
    let mut book = column_a(&["1", "2", "3", "4"]);
    add(&mut book, "A1:A2", HighlightRule::GreaterThan(text("0")));
    add(&mut book, "A1:A4", HighlightRule::LessThan(text("9")));
    add(&mut book, "C1:C4", HighlightRule::LessThan(text("9")));
    book.model
        .add_conditional_formatting(0, "A2:B2", color_scale())
        .unwrap();
    let before = stored_rules(&book);
    let selection = areas("A1:A2 B2");

    let outlook = book
        .clear_rules_outlook(SHEET, &selection, || false)
        .unwrap();
    assert_eq!(
        outlook,
        ClearedRules {
            removed: 2,
            trimmed: 1,
            others: vec![(OtherRule::ColorScale, 1)],
        }
    );
    assert_eq!(stored_rules(&book), before, "the outlook changes nothing");

    assert_eq!(
        book.clear_rules(SHEET, &selection, || false).unwrap(),
        outlook
    );
    let sheet = &book.model.get_model().workbook.worksheets[0];
    let ranges: Vec<&str> = sheet
        .conditional_formatting
        .iter()
        .map(|rule| rule.range.as_str())
        .collect();
    assert_eq!(ranges, ["A3:A4", "C1:C4"]);
    assert!(!filled(&book, "A1") && filled(&book, "A3") && filled(&book, "C1"));

    book.undo().unwrap();
    assert_eq!(stored_rules(&book), before);
    assert!(filled(&book, "A1"));
}

#[test]
fn clearing_where_no_rule_reaches_changes_nothing() {
    let mut book = column_a(&["1"]);
    add(&mut book, "A1", HighlightRule::GreaterThan(text("0")));
    let cleared = book.clear_rules(SHEET, &areas("B1:B9"), || false).unwrap();
    assert_eq!(cleared, ClearedRules::default());
    // Nothing to clear records no undo step: the step that undoes is still the add.
    book.undo().unwrap();
    assert!(!filled(&book, "A1"));
}

#[test]
fn clearing_part_of_a_whole_column_rule_keeps_the_rest() {
    let mut book = column_a(&["1", "2", "3"]);
    add(&mut book, "A:A", HighlightRule::LessThan(text("9")));
    let cleared = book.clear_rules(SHEET, &areas("A2:A3"), || false).unwrap();
    assert_eq!((cleared.removed, cleared.trimmed), (0, 1));
    assert!(filled(&book, "A1") && !filled(&book, "A2") && filled(&book, "A4"));
    let cleared = book.clear_rules(SHEET, &areas("A:A"), || false).unwrap();
    assert_eq!((cleared.removed, cleared.trimmed), (1, 0));
    assert!(!filled(&book, "A1") && !filled(&book, "A4"));
}

fn foreign_rules_file(dir: &std::path::Path) -> std::path::PathBuf {
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let sheet = workbook.add_worksheet();
    for row in 0..10u32 {
        sheet.write_number(row, 0, f64::from(row)).unwrap();
        sheet.write_number(row, 1, f64::from(row * 3 % 7)).unwrap();
    }
    let purple = Format::new().set_background_color("#7030A0");
    let custom = ConditionalFormatCell::new()
        .set_rule(ConditionalFormatCellRule::GreaterThan(5))
        .set_format(&purple);
    sheet.add_conditional_format(0, 0, 9, 0, &custom).unwrap();
    let formula = ConditionalFormatFormula::new()
        .set_rule("=$B1>3")
        .set_format(&purple);
    sheet.add_conditional_format(0, 0, 9, 1, &formula).unwrap();
    let top = ConditionalFormatTop::new()
        .set_rule(ConditionalFormatTopRule::Top(3))
        .set_format(&purple);
    sheet.add_conditional_format(0, 1, 9, 1, &top).unwrap();
    sheet
        .add_conditional_format(0, 2, 9, 2, &ConditionalFormat3ColorScale::new())
        .unwrap();
    sheet
        .add_conditional_format(0, 3, 9, 3, &ConditionalFormatDataBar::new())
        .unwrap();
    let path = dir.join("rules.xlsx");
    std::fs::write(&path, workbook.save_to_buffer().unwrap()).unwrap();
    path
}

fn part(xlsx: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(xlsx)).unwrap();
    let mut xml = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

// Each rule with its range, priority and format, in a fixed order.
fn described_rules(book: &Workbook) -> Vec<String> {
    let model = book.model.get_model();
    let mut rules: Vec<String> = model.workbook.worksheets[0]
        .conditional_formatting
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let format = model.get_dxf_for_conditional_formatting(0, index).unwrap();
            format!(
                "{}|{}|{:?}|{format:?}",
                rule.range, rule.priority, rule.cf_rule
            )
        })
        .collect();
    rules.sort();
    rules
}

#[test]
fn a_saved_rule_is_written_for_excel_and_foreign_rules_stay_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = foreign_rules_file(dir.path());
    let mut book = open_xlsx(&path).unwrap().workbook;
    let foreign = described_rules(&book);
    assert_eq!(foreign.len(), 5);
    book.add_highlight_rule(
        SHEET,
        &areas("E1:E9"),
        &HighlightRule::GreaterThan(text("10")),
        Preset::LightRedFillDarkRedText,
        || false,
    )
    .unwrap();
    let ours = described_rules(&book)
        .into_iter()
        .find(|rule| rule.starts_with("E1:E9"))
        .unwrap();

    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    save_xlsx(snapshot).unwrap();
    let saved = std::fs::read(&path).unwrap();
    let sheet = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains(r#"<conditionalFormatting sqref="E1:E9"><cfRule type="cellIs" dxfId="#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"priority="1" operator="greaterThan"><formula>10</formula></cfRule>"#),
        "{sheet}"
    );
    let styles = part(&saved, "xl/styles.xml");
    assert!(
        styles.contains(
            r#"<color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/>"#
        ),
        "{styles}"
    );

    let reopened = open_xlsx(&path).unwrap().workbook;
    let mut expected = foreign;
    expected.push(ours);
    expected.sort();
    assert_eq!(described_rules(&reopened), expected);
}

fn highlight_rule() -> impl Strategy<Value = HighlightRule> {
    let value =
        prop::sample::select(vec!["0", "3", "-2", "b", "=$A$1", "TRUE"]).prop_map(str::to_string);
    prop_oneof![
        value.clone().prop_map(HighlightRule::GreaterThan),
        value.clone().prop_map(HighlightRule::LessThan),
        (value.clone(), value.clone()).prop_map(|(a, b)| HighlightRule::Between(a, b)),
        value.clone().prop_map(HighlightRule::EqualTo),
        value.prop_map(HighlightRule::TextContains),
        Just(HighlightRule::Duplicates(Repeats::Duplicate)),
        Just(HighlightRule::Duplicates(Repeats::Unique)),
    ]
}

fn selection() -> impl Strategy<Value = Vec<Range>> {
    let area = (0u32..6, 0u16..4, 0u32..6, 0u16..4).prop_map(|(a, b, c, d)| {
        Range::new(
            CellPos::new(RowIdx::new(a).unwrap(), ColIdx::new(b).unwrap()),
            CellPos::new(RowIdx::new(c).unwrap(), ColIdx::new(d).unwrap()),
        )
    });
    prop::collection::vec(area, 1..3)
}

// The rules of the sheet and how every cell of the corner is drawn.
fn sheet_state(book: &Workbook) -> (String, Vec<CellStyle>) {
    let shown = Range::new(CellPos::default(), pos("E8"));
    let styles = shown
        .positions()
        .map(|at| book.shown_style(SHEET, at).unwrap())
        .collect();
    (stored_rules(book), styles)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn adding_or_clearing_then_undoing_restores_the_sheet_exactly(
        values in prop::collection::vec(
            prop::sample::select(vec!["", "1", "3", "b", "B", "=1/0", "TRUE"]),
            12,
        ),
        earlier in prop::collection::vec((highlight_rule(), selection()), 0..3),
        rule in highlight_rule(),
        preset in prop::sample::select(Preset::ALL.to_vec()),
        target in selection(),
        clear in any::<bool>(),
    ) {
        let rows: Vec<Vec<String>> = values
            .chunks(3)
            .map(|row| row.iter().map(|v| v.to_string()).collect())
            .collect();
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        for (rule, areas) in &earlier {
            book.add_highlight_rule(SHEET, areas, rule, Preset::RedText, || false).unwrap();
        }
        let before = sheet_state(&book);
        let changed = if clear {
            let cleared = book.clear_rules(SHEET, &target, || false).unwrap();
            cleared.removed + cleared.trimmed > 0
        } else {
            book.add_highlight_rule(SHEET, &target, &rule, preset, || false).unwrap() == RuleAdded::Added
        };
        let after = sheet_state(&book);
        if !changed {
            prop_assert_eq!(&after, &before);
            return Ok(());
        }
        book.undo().unwrap();
        prop_assert_eq!(sheet_state(&book), before);
        book.redo().unwrap();
        prop_assert_eq!(sheet_state(&book), after);
    }

    // The selection reaches past the cells with values, so Duplicate Values previews over
    // its selection cut to the used range while the stored rule reads the whole of it.
    #[test]
    fn a_preview_finds_the_cells_the_stored_rule_formats(
        values in prop::collection::vec(
            prop::sample::select(vec!["", "1", "3", "b", "B", "=1/0", "TRUE"]),
            12,
        ),
        rule in highlight_rule(),
        target in selection(),
    ) {
        let rows: Vec<Vec<String>> = values
            .chunks(3)
            .map(|row| row.iter().map(|v| v.to_string()).collect())
            .collect();
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        let shown = Range::new(CellPos::default(), pos("E8"));
        let preview = book
            .preview_highlight_rule(SHEET, &target, &rule, Preset::LightRedFill, shown)
            .unwrap();
        let RulePreview::Cells(cells) = preview else {
            return Err(TestCaseError::fail("the preview was skipped"));
        };
        let previewed: Vec<CellPos> = cells.into_iter().map(|(at, _)| at).collect();
        book.add_highlight_rule(SHEET, &target, &rule, Preset::LightRedFill, || false).unwrap();
        let formatted: Vec<CellPos> = shown
            .positions()
            .filter(|at| book.shown_style(SHEET, *at).unwrap().fill == LIGHT_RED)
            .collect();
        prop_assert_eq!(previewed, formatted);
    }
}
