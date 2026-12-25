#![allow(clippy::unwrap_used)]

use zenkai_engine::{Blanks, Engine, EngineError, Orientation, PasteContent, Workbook};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const LIMIT: usize = 8_192;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// As long as Excel allows, ending in `reference`.
fn longest_formula(reference: &str) -> String {
    let frame = "=\"\"&".len() + reference.len();
    format!("=\"{}\"&{reference}", "x".repeat(LIMIT - frame))
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in cells {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn inputs(book: &Workbook, cells: &str) -> Vec<String> {
    range(cells)
        .positions()
        .map(|cell| book.input(SHEET, cell))
        .collect()
}

fn paste_over(
    book: &mut Workbook,
    source: &str,
    target: &str,
    orientation: Orientation,
) -> Result<(), EngineError> {
    let copied = book.copy(SHEET, range(source)).unwrap();
    book.paste_special(
        SHEET,
        range(target),
        &copied,
        PasteContent::All,
        orientation,
        Blanks::Paste,
    )
    .map(|_| ())
}

#[test]
fn a_pasted_copy_that_passes_the_formula_limit_is_refused_and_changes_nothing() {
    let source = longest_formula("Y1");
    let mut book = book_with(&[("A1", &source), ("C1", "kept")]);
    let depth = book.undo_depth();
    let copied = book.copy(SHEET, range("A1")).unwrap();

    assert!(book.paste(SHEET, at("C1"), &copied, false).is_err());
    assert_eq!(inputs(&book, "A1:C1"), [source.as_str(), "", "kept"]);
    assert_eq!(book.undo_depth(), depth);

    book.paste(SHEET, at("B1"), &copied, false).unwrap();
    assert_eq!(book.input(SHEET, at("B1")), longest_formula("Z1"));
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("B1")), "");
}

#[test]
fn a_refused_cell_leaves_the_rest_of_its_block_unwritten() {
    let source = longest_formula("Y1");
    let mut book = book_with(&[("A1", "7"), ("A2", &source), ("A3", "8")]);
    let depth = book.undo_depth();
    let copied = book.copy(SHEET, range("A1:A3")).unwrap();
    assert!(book.paste(SHEET, at("C1"), &copied, false).is_err());
    assert_eq!(inputs(&book, "C1:C3"), ["", "", ""]);
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn one_formula_over_a_range_is_refused_when_its_last_copy_passes_the_limit() {
    let source = longest_formula("$Y8");
    let mut book = book_with(&[("A1", &source)]);
    let depth = book.undo_depth();
    assert!(paste_over(&mut book, "A1", "A2:A3", Orientation::AsCopied).is_err());
    assert_eq!(inputs(&book, "A1:A3"), [source.as_str(), "", ""]);
    assert_eq!(book.undo_depth(), depth);

    let source = longest_formula("$Y7");
    book.set_input(SHEET, at("A1"), &source).unwrap();
    paste_over(&mut book, "A1", "A2:A3", Orientation::AsCopied).unwrap();
    assert_eq!(
        inputs(&book, "A2:A3"),
        [longest_formula("$Y8"), longest_formula("$Y9")]
    );
}

#[test]
fn a_copy_refused_in_a_later_tile_takes_back_the_tiles_before_it() {
    let source = longest_formula("$Y7");
    let mut book = book_with(&[("A1", &source), ("A2", "7")]);
    let depth = book.undo_depth();
    assert!(paste_over(&mut book, "A1:A2", "A3:A6", Orientation::AsCopied).is_err());
    assert_eq!(inputs(&book, "A3:A6"), ["", "", "", ""]);
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn a_transposed_copy_that_passes_the_limit_is_refused() {
    let source = longest_formula("Y1");
    let mut book = book_with(&[("A1", &source), ("A2", "7")]);
    let depth = book.undo_depth();
    assert!(paste_over(&mut book, "A1:A2", "C1", Orientation::Transposed).is_err());
    assert_eq!(inputs(&book, "C1:D1"), ["", ""]);
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn a_cut_whose_references_gain_a_sheet_name_past_the_limit_is_refused() {
    let source = longest_formula("Y1");
    let mut book = book_with(&[("A1", &source)]);
    book.add_sheet().unwrap();
    let other = SheetId(1);
    let depth = book.undo_depth();
    let copied = book.copy(SHEET, range("A1")).unwrap();
    assert!(book.paste(other, at("A1"), &copied, true).is_err());
    assert_eq!(book.input(SHEET, at("A1")), source);
    assert_eq!(book.input(other, at("A1")), "");
    assert_eq!(book.undo_depth(), depth);

    book.paste(SHEET, at("C1"), &copied, true).unwrap();
    assert_eq!(inputs(&book, "A1:C1"), ["", "", source.as_str()]);
}

#[test]
fn a_cut_that_lengthens_a_formula_reading_it_past_the_limit_is_refused() {
    let reader = longest_formula("A1");
    let mut book = book_with(&[("A1", "7"), ("B1", &reader), ("D1", "=A1*2")]);
    book.add_sheet().unwrap();
    let other = SheetId(1);
    book.set_input(other, at("B2"), "kept").unwrap();
    let depth = book.undo_depth();
    let copied = book.copy(SHEET, range("A1")).unwrap();
    for (sheet, target) in [(other, "B2"), (SHEET, "A10")] {
        assert!(book.paste(sheet, at(target), &copied, true).is_err());
        assert_eq!(
            inputs(&book, "A1:D1"),
            ["7", reader.as_str(), "", "=A1*2"],
            "{target}"
        );
        assert_eq!(book.input(other, at("B2")), "kept", "{target}");
        assert_eq!(book.input(SHEET, at("A10")), "", "{target}");
        assert_eq!(book.undo_depth(), depth, "{target}");
        assert_eq!(book.cell(SHEET, at("D1")).text, "14", "{target}");
    }

    book.paste(SHEET, at("A9"), &copied, true).unwrap();
    assert_eq!(book.input(SHEET, at("B1")), longest_formula("A9"));
    assert_eq!(book.cell(SHEET, at("D1")).text, "14");
    book.undo().unwrap();
    assert_eq!(inputs(&book, "A1:D1"), ["7", reader.as_str(), "", "=A1*2"]);
}

#[test]
fn a_text_that_starts_like_a_formula_is_pasted_whatever_its_length() {
    let text = format!("'={}", "x".repeat(LIMIT));
    let mut book = book_with(&[("A1", &text)]);
    let copied = book.copy(SHEET, range("A1")).unwrap();
    book.paste(SHEET, at("C1"), &copied, false).unwrap();
    assert_eq!(book.input(SHEET, at("C1")), text);
}
