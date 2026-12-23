// Undoing a paste whose cells spill over each other brings the sheet back as it was: no value
// of a spill that is gone stays, on screen or in the saved file.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Blanks, Engine, EngineError, Orientation, PasteContent, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn book(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in cells {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn shown(book: &Workbook) -> Vec<String> {
    let mut cells = Vec::new();
    for row in 1..=14 {
        for column in 'A'..='P' {
            let cell = format!("{column}{row}");
            let text = book.cell(SHEET, at(&cell)).text;
            let input = book.input(SHEET, at(&cell));
            if !text.is_empty() || !input.is_empty() {
                cells.push(format!("{cell}: {input} shows {text}"));
            }
        }
    }
    cells
}

struct Paste {
    from: Range,
    to: Range,
    content: PasteContent,
    orientation: Orientation,
    blanks: Blanks,
}

fn plain(from: &str, to: &str) -> Paste {
    Paste {
        from: range(from),
        to: range(to),
        content: PasteContent::All,
        orientation: Orientation::AsCopied,
        blanks: Blanks::Paste,
    }
}

fn try_paste(book: &mut Workbook, paste: &Paste) -> Result<(), EngineError> {
    let copied = book.copy(SHEET, paste.from).unwrap();
    book.paste_special(
        SHEET,
        paste.to,
        &copied,
        paste.content,
        paste.orientation,
        paste.blanks,
    )
}

fn paste(book: &mut Workbook, wanted: &Paste) {
    try_paste(book, wanted).unwrap();
}

// Pastes, undoes it, redoes it and undoes it again. Every check runs, so one that fails does
// not hide the others.
fn assert_undone(cells: &[(&str, &str)], wanted: &Paste) {
    let mut book = book(cells);
    let (before, end) = (shown(&book), book.used_end(SHEET));
    paste(&mut book, wanted);
    let pasted = shown(&book);
    assert_ne!(pasted, before, "the paste wrote nothing");
    let mut wrong = Vec::new();
    let mut check = |what: &str, found: Vec<String>, expected: &Vec<String>| {
        if found != *expected {
            wrong.push(format!("{what}: {found:?}, not {expected:?}"));
        }
    };
    let used = |book: &Workbook| vec![format!("{:?}", book.used_end(SHEET))];
    let used_before = vec![format!("{end:?}")];
    book.undo().unwrap();
    check("undone", shown(&book), &before);
    check("used range undone", used(&book), &used_before);
    let saved = Workbook::from_xlsx_bytes(&book.to_xlsx().unwrap(), "saved").unwrap();
    check("undone and saved", shown(&saved), &before);
    book.redo().unwrap();
    check("redone", shown(&book), &pasted);
    book.undo().unwrap();
    check("undone again", shown(&book), &before);
    check("used range undone again", used(&book), &used_before);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_case_reported() {
    let cells = [("D6", "=SEQUENCE(1,MAX(1,MIN(3,A7)))")];
    assert_undone(&cells, &plain("D6", "D1:E1"));
}

#[test]
fn one_cell_that_spills_right_pasted_over_a_row() {
    let cells = [("D6", "=SEQUENCE(1,3)")];
    assert_undone(&cells, &plain("D6", "D1:E1"));
    assert_undone(&cells, &plain("D6", "A1:E1"));
}

#[test]
fn one_cell_that_spills_down_pasted_over_a_column() {
    let cells = [("A1", "=SEQUENCE(3)")];
    assert_undone(&cells, &plain("A1", "D1:D4"));
}

#[test]
fn only_the_formula_pasted_over_a_row() {
    let cells = [("D6", "=SEQUENCE(1,3)")];
    let formulas = Paste {
        content: PasteContent::Formulas,
        ..plain("D6", "D1:E1")
    };
    assert_undone(&cells, &formulas);
}

#[test]
fn a_transposed_cell_pasted_over_a_row() {
    let cells = [("D6", "=SEQUENCE(1,3)")];
    let transposed = Paste {
        orientation: Orientation::Transposed,
        ..plain("D6", "D1:E1")
    };
    assert_undone(&cells, &transposed);
}

#[test]
fn a_block_of_two_cells_repeated_along_a_row() {
    let cells = [("A6", "1"), ("B6", "=SEQUENCE(1,3)")];
    assert_undone(&cells, &plain("A6:B6", "A1:D1"));
}

// The next three never kept a wrong value: nothing evaluates between taking the old cells and
// writing them, or each step undoes its own spill.

#[test]
fn a_block_of_two_cells_pasted_once() {
    let cells = [
        ("A6", "=SEQUENCE(1,3)"),
        ("B7", "1"),
        ("A7", "=SEQUENCE(1,1)"),
    ];
    assert_undone(&cells, &plain("A6:A7", "D1"));
}

#[test]
fn typing_over_a_spill_and_undoing_both_steps() {
    let mut book = book(&[("A9", "x")]);
    let (before, end) = (shown(&book), book.used_end(SHEET));
    book.set_input(SHEET, at("D1"), "=SEQUENCE(1,3)").unwrap();
    let spilled = shown(&book);
    book.set_input(SHEET, at("E1"), "=SEQUENCE(1,3)").unwrap();
    book.undo().unwrap();
    assert_eq!(shown(&book), spilled);
    book.undo().unwrap();
    assert_eq!(shown(&book), before);
    assert_eq!(book.used_end(SHEET), end);
}

#[test]
fn pasting_one_cell_over_a_spill_and_undoing_both_steps() {
    let mut book = book(&[("A9", "x")]);
    let (before, end) = (shown(&book), book.used_end(SHEET));
    book.set_input(SHEET, at("D1"), "=SEQUENCE(1,3)").unwrap();
    let spilled = shown(&book);
    paste(&mut book, &plain("A9", "E1"));
    book.undo().unwrap();
    assert_eq!(shown(&book), spilled);
    book.undo().unwrap();
    assert_eq!(shown(&book), before);
    assert_eq!(book.used_end(SHEET), end);
}

const SIDE: u32 = 6;

fn cell_at(row: u32, column: u32) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(column)),
    )
}

fn content() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "=SEQUENCE(1,2)",
        "=SEQUENCE(1,3)",
        "=SEQUENCE(2)",
        "=SEQUENCE(3)",
        "=SEQUENCE(2,2)",
        "=SEQUENCE(1,1)",
        "=1+1",
        "7",
        "8.5",
        "text",
    ])
}

fn typed() -> impl Strategy<Value = Vec<(CellPos, &'static str)>> {
    let cell = (0..SIDE, 0..SIDE).prop_map(|(row, column)| cell_at(row, column));
    prop::collection::vec((cell, content()), 1..6)
}

// From the place of one of the typed cells, so something is always copied.
fn random_paste() -> impl Strategy<Value = (prop::sample::Index, [u32; 6], [bool; 3])> {
    let sizes = prop_oneof![2 => Just([1, 1]), 1 => [1..4u32, 1..4u32]];
    let place = (sizes, [0..SIDE, 0..SIDE], [1..5u32, 1..5u32]);
    (any::<prop::sample::Index>(), place, any::<[bool; 3]>()).prop_map(
        |(source, ([height, width], [row, column], [rows, columns]), choices)| {
            (source, [height, width, row, column, rows, columns], choices)
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn any_paste_among_spills_is_undone(
        cells in typed(),
        (source, [height, width, row, column, rows, columns], choices) in random_paste(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in &cells {
            book.set_input(SHEET, *cell, text).unwrap();
        }
        let (before, end) = (shown(&book), book.used_end(SHEET));
        // Which of two formulas that spill over the same cell gets it can depend on the order
        // they were typed in, which undo does not keep.
        prop_assume!(!before.iter().any(|cell| cell.contains("#SPILL!")));
        let from = source.get(&cells).0;
        let [formulas, transposed, skip] = choices;
        let wanted = Paste {
            from: Range::new(
                from,
                cell_at(from.row.get() + height - 1, u32::from(from.col.get()) + width - 1),
            ),
            to: Range::new(
                cell_at(row, column),
                cell_at(row + rows - 1, column + columns - 1),
            ),
            content: if formulas { PasteContent::Formulas } else { PasteContent::All },
            orientation: if transposed { Orientation::Transposed } else { Orientation::AsCopied },
            blanks: if skip { Blanks::Skip } else { Blanks::Paste },
        };
        let depth = book.undo_depth();
        if try_paste(&mut book, &wanted).is_err() {
            prop_assert_eq!(shown(&book), before);
            prop_assert_eq!(book.used_end(SHEET), end);
            prop_assert_eq!(book.undo_depth(), depth);
            return Ok(());
        }
        // Skipping blanks can leave nothing to write, and so nothing to undo.
        prop_assume!(book.undo_depth() == depth + 1);
        for again in [false, true] {
            if again {
                book.redo().unwrap();
            }
            book.undo().unwrap();
            prop_assert_eq!(&shown(&book), &before, "again: {}", again);
            prop_assert_eq!(book.used_end(SHEET), end, "again: {}", again);
        }
    }
}
