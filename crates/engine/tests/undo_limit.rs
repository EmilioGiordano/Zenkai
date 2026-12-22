// Spec: when the history passes its limit the oldest steps go whole, and what the workbook
// keeps beside the model for undo stays with the steps that are left.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, EngineError, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);
const ONLY_THE_NEWEST: usize = 1;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn number_texts() -> Workbook {
    let rows: Vec<Vec<String>> = (1..=6).map(|row| vec![row.to_string()]).collect();
    Workbook::from_inputs_with_text(&rows, |_| true).unwrap()
}

fn ignored(book: &Workbook) -> Vec<u32> {
    (0..8)
        .filter(|row| {
            book.number_text_ignored(SHEET, CellPos::new(RowIdx::clamped(*row), at("A1").col))
        })
        .map(|row| u32::try_from(row).unwrap())
        .collect()
}

fn reopened(book: &Workbook) -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Copy).unwrap()).unwrap();
    open_xlsx(&path).unwrap().workbook
}

#[test]
fn a_dropped_line_edit_never_gives_its_ignores_back() {
    let mut book = number_texts();
    book.ignore_number_text(SHEET, &[at("A3")], true).unwrap();
    book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    assert_eq!(ignored(&book), [4]);
    book.limit_undo_history(ONLY_THE_NEWEST);
    book.undo().unwrap();
    assert_eq!(ignored(&book), [3]);
    for _ in 0..3 {
        assert!(!book.can_undo());
        book.undo().unwrap();
        assert_eq!(ignored(&book), [3]);
        assert_eq!(book.input(SHEET, at("A4")), "3");
    }
    assert_eq!(ignored(&reopened(&book)), [3]);
    book.redo().unwrap();
    assert_eq!(ignored(&book), [4]);
}

#[test]
fn an_ignore_older_than_a_dropped_step_stays_and_a_newer_one_is_undone() {
    let mut book = number_texts();
    book.limit_undo_history(ONLY_THE_NEWEST);
    book.ignore_number_text(SHEET, &[at("A1")], true).unwrap();
    book.set_input(SHEET, at("C1"), "1").unwrap();
    book.set_input(SHEET, at("C1"), "2").unwrap();
    book.ignore_number_text(SHEET, &[at("A2")], true).unwrap();
    assert_eq!(ignored(&book), [0, 1]);
    book.undo().unwrap();
    assert_eq!(ignored(&book), [0]);
    assert!(book.can_redo());
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("C1")), "1");
    assert!(!book.can_undo());
    book.undo().unwrap();
    assert_eq!(ignored(&book), [0]);
    book.redo().unwrap();
    book.redo().unwrap();
    assert_eq!(book.input(SHEET, at("C1")), "2");
    assert_eq!(ignored(&book), [0, 1]);
    assert!(!book.can_redo());
}

#[test]
fn an_edit_that_drops_a_step_empties_the_redo_of_an_ignore() {
    let mut book = number_texts();
    book.limit_undo_history(ONLY_THE_NEWEST);
    book.set_input(SHEET, at("C1"), "1").unwrap();
    book.ignore_number_text(SHEET, &[at("A2")], true).unwrap();
    book.undo().unwrap();
    book.set_input(SHEET, at("C1"), "2").unwrap();
    assert!(!book.can_redo());
    book.redo().unwrap();
    assert_eq!(ignored(&book), Vec::<u32>::new());
}

#[test]
fn a_command_taken_back_leaves_the_history_as_it_was() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "1").unwrap();
    book.set_input(SHEET, at("A1"), "2").unwrap();
    book.limit_undo_history(ONLY_THE_NEWEST);
    let before = (
        book.undo_depth(),
        book.dropped_undo_steps(),
        book.undo_history_bytes(),
    );
    for _ in 0..3 {
        book.set_input(SHEET, at("A1"), "3").unwrap();
        book.take_back_past(before.0).unwrap();
        let after = (
            book.undo_depth(),
            book.dropped_undo_steps(),
            book.undo_history_bytes(),
        );
        assert_eq!(after, before);
        assert!(!book.can_redo());
    }
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("A1")), "1");
    assert!(!book.can_undo());
}

#[test]
fn a_command_taken_back_keeps_the_ignores_and_moves_of_the_steps_it_dropped() {
    let mut book = number_texts();
    book.ignore_number_text(SHEET, &[at("A3")], true).unwrap();
    book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
    book.limit_undo_history(book.undo_history_bytes());
    let depth = book.undo_depth();
    let failed: Result<(), _> = book.as_one_undo_step(|book| {
        book.insert_rows(SHEET, RowIdx::clamped(0), 3)?;
        book.set_input(SHEET, at("A9"), "part")?;
        Err(EngineError::Cancelled)
    });
    assert!(failed.is_err());
    assert!(book.dropped_undo_steps() > 0);
    book.take_back_past(depth).unwrap();
    assert_eq!(book.dropped_undo_steps(), 0);
    assert_eq!(ignored(&book), [4]);
    book.undo().unwrap();
    assert_eq!(ignored(&book), [3]);
    book.undo().unwrap();
    assert_eq!(ignored(&book), [2]);
    assert_eq!(book.input(SHEET, at("A3")), "3");
}

#[test]
fn a_grouped_edit_stays_or_goes_as_one() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "before").unwrap();
    book.limit_undo_history(ONLY_THE_NEWEST);
    book.as_one_undo_step(|book| {
        book.set_input(SHEET, at("A1"), "one")?;
        book.apply_style(SHEET, Range::single(at("A1")), StyleChange::Bold(true))?;
        book.insert_rows(SHEET, RowIdx::clamped(0), 1)
    })
    .unwrap();
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("A1")), "before");
    assert!(!book.cell(SHEET, at("A1")).style.bold);
    assert!(!book.can_undo());
    book.redo().unwrap();
    assert_eq!(book.input(SHEET, at("A2")), "one");
    book.set_input(SHEET, at("B5"), "after").unwrap();
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("A2")), "one");
    assert!(book.cell(SHEET, at("A2")).style.bold);
    assert!(!book.can_undo());
}

#[test]
fn a_new_workbook_keeps_every_step_of_ordinary_work() {
    let mut book = Workbook::new_empty().unwrap();
    for row in 0..500 {
        let pos = CellPos::new(RowIdx::clamped(row), at("A1").col);
        book.set_input(SHEET, pos, "=1+1").unwrap();
    }
    assert!(book.undo_history_bytes() < 1024 * 1024);
    for _ in 0..500 {
        book.undo().unwrap();
    }
    assert!(!book.can_undo());
    assert!(book.filled_cells(SHEET).is_empty());
}
