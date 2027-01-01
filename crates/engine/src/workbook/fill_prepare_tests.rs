// Spec (#420): a fill is built off to the side before its undo step opens, so a cancel
// writes nothing and adds no undo step, whether or not its formula can be shared.
use std::sync::atomic::AtomicU64;

use super::*;

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn book_with(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in cells {
        book.set_input(SHEET, pos(a1), text).unwrap();
    }
    book
}

fn row_texts(_: &Model, at: CellPos) -> Result<String, EngineError> {
    Ok(format!("row {}", at.row.get()))
}

#[test]
fn a_formula_that_cannot_be_shared_gets_its_texts_before_anything_is_written() {
    // A1's reference to the last row leaves the sheet once moved down, so it is not shared.
    let book = book_with(&[("A1", "=A1048576"), ("B1", "=C1")]);
    let never = AtomicBool::new(false);
    let lines = vec![
        (Some(range("A1")), range("A2:A4")),
        (Some(range("B1")), range("B2:B4")),
        (None, range("C2:C3")),
    ];
    let prepared = book
        .prepare_lines(SHEET, lines, &row_texts, &mut Watch::cancel_only(&never))
        .unwrap();
    let texts = |rows: &[&str]| -> Vec<Vec<String>> {
        rows.iter().map(|text| vec![text.to_string()]).collect()
    };
    assert!(matches!(
        &prepared[0],
        PreparedLine::Texts { line, rows, .. }
            if *line == range("A2:A4") && *rows == texts(&["row 1", "row 2", "row 3"])
    ));
    assert!(matches!(
        &prepared[1],
        PreparedLine::Shared { source, line } if *source == pos("B1") && *line == range("B2:B4")
    ));
    assert!(matches!(
        &prepared[2],
        PreparedLine::Texts { line, rows, .. }
            if *line == range("C2:C3") && *rows == texts(&["row 1", "row 2"])
    ));
}

#[test]
fn a_cancelled_fill_whose_formula_cannot_be_shared_writes_nothing_and_adds_no_undo_step() {
    let mut book = book_with(&[("A1", "=A1048576")]);
    let cancel = AtomicBool::new(true);
    let progress = AtomicU64::new(0);
    let filled = book.extend_watched(
        SHEET,
        range("A1"),
        range("A1:A20"),
        FillMode::Auto,
        &mut Watch::new(&cancel, &progress),
    );
    assert!(matches!(filled, Err(EngineError::Cancelled)));
    assert_eq!(book.input(SHEET, pos("A2")), "");
    assert_eq!(book.input(SHEET, pos("A20")), "");
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("A1")), "");
}

#[test]
fn an_unshared_formula_still_fills_as_text_when_nothing_cancels() {
    let mut book = book_with(&[("A1", "=A1048576")]);
    let never = AtomicBool::new(false);
    book.extend_watched(
        SHEET,
        range("A1"),
        range("A1:A3"),
        FillMode::Auto,
        &mut Watch::cancel_only(&never),
    )
    .unwrap();
    assert!(book.input(SHEET, pos("A2")).starts_with('='));
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("A2")), "");
    assert_eq!(book.input(SHEET, pos("A1")), "=A1048576");
}
