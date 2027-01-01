// Sorts of whole rows that have formats of their own: a blank slot shows the format of its row,
// which stays in place, so the slots that move are written to keep their look.

use std::rc::Rc;

use ironcalc::base::types::Style;
use zenkai_types::{HAlign, MAX_COLS, MAX_ROWS, Range, Rgb, StyleChange};

use super::state::{SheetState, Value, first_difference};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::sort_range::MAX_SORT_CELLS;
use crate::workbook::{Engine, Workbook};

fn whole_rows(first: u32, last: u32) -> Range {
    Range::new(pos(first, 0), pos(last, MAX_COLS - 1))
}

type Look = (Value, Option<String>, Rc<Style>);

fn looks(state: &SheetState, row: i32) -> Vec<Look> {
    (1..=i32::from(MAX_COLS))
        .map(|column| match state.cells.get(&(row, column)) {
            Some(cell) => (
                cell.value.clone(),
                cell.formula.clone(),
                Rc::clone(&cell.style),
            ),
            None => (
                Value::Nothing,
                None,
                Rc::clone(state.slot_style(row, column)),
            ),
        })
        .collect()
}

#[test]
fn whole_rows_with_formats_keep_their_look_there_and_back() {
    const ROWS: u32 = 5;
    let mut book = Workbook::new_empty().unwrap();
    for row in 0..ROWS {
        let key = (ROWS - row).to_string();
        book.set_input(DATA, pos(row, 0), &key).unwrap();
        book.set_input(DATA, pos(row, 2), &format!("=A{}*2", row + 1))
            .unwrap();
    }
    let whole_column = Range::new(pos(0, 1), pos(MAX_ROWS - 1, 1));
    for (range, change) in [
        (whole_column, StyleChange::Bold(true)),
        (whole_rows(0, 0), StyleChange::Fill(Some(Rgb(0xFF_FF_00)))),
        (
            whole_rows(1, 1),
            StyleChange::FontColor(Some(Rgb(0xFF_00_00))),
        ),
        (whole_rows(3, 3), StyleChange::Align(HAlign::Center)),
        (Range::single(pos(4, 6)), StyleChange::Italic(true)),
    ] {
        book.apply_style(DATA, range, change).unwrap();
    }
    let before = SheetState::of_all(&book);
    let key = pos(0, 0).col;
    book.sort(DATA, whole_rows(0, ROWS - 1), key, false)
        .unwrap();
    let sorted = SheetState::of_all(&book);
    let last_row = i32::try_from(ROWS).unwrap();
    for row in 1..=last_row {
        let source = last_row + 1 - row;
        assert!(
            looks(&before[0], source) == looks(&sorted[0], row),
            "row {row}"
        );
    }
    book.undo().unwrap();
    assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
    book.redo().unwrap();
    assert_eq!(first_difference(&sorted, &SheetState::of_all(&book)), None);

    book.sort(DATA, whole_rows(0, ROWS - 1), key, true).unwrap();
    let back = SheetState::of_all(&book);
    for row in 1..=last_row {
        assert!(looks(&before[0], row) == looks(&back[0], row), "row {row}");
    }
    assert_eq!(before[0].rows, back[0].rows);
    book.undo().unwrap();
    assert_eq!(first_difference(&sorted, &SheetState::of_all(&book)), None);
}

// Keys from the last to the first below a row for the titles, and the first half of the rows with
// a format, so a sort moves each row to one that looks another way.
fn half_formatted(rows: u32) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for row in 1..=rows {
        let key = (rows + 1 - row).to_string();
        book.set_input(DATA, pos(row, 0), &key).unwrap();
    }
    book.apply_style(DATA, whole_rows(1, rows / 2), StyleChange::Bold(true))
        .unwrap();
    book
}

// A range within the limit had to fit before the blank slots were counted, and still does.
#[test]
fn a_range_of_as_many_slots_as_a_sort_takes_fits_when_all_of_them_are_written() {
    const COLUMNS: u16 = 1_000;
    let rows = u32::try_from(MAX_SORT_CELLS).unwrap() / u32::from(COLUMNS);
    let mut book = half_formatted(rows);
    let before = SheetState::of(&book, DATA);
    let range = Range::new(pos(1, 0), pos(rows, COLUMNS - 1));
    assert_eq!(range.cell_count(), MAX_SORT_CELLS);
    let key = pos(0, 0).col;
    for (descending, first) in [(false, "1"), (true, "1000")] {
        book.sort(DATA, range, key, descending).unwrap();
        let stored = book.model.get_model().workbook.worksheets[0]
            .sheet_data
            .iter()
            .count();
        assert_eq!(u64::try_from(stored).unwrap(), MAX_SORT_CELLS);
        assert_eq!(book.input(DATA, pos(1, 0)), first);
    }
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(before.difference(&SheetState::of(&book, DATA)), None);
}

#[test]
fn rows_whose_look_takes_too_many_cells_are_refused_before_any_change() {
    let rows = u32::try_from(MAX_SORT_CELLS).unwrap() / u32::from(MAX_COLS) + 1;
    let rows = rows.next_multiple_of(2);
    let mut book = half_formatted(rows);
    book.toggle_auto_filter(DATA, whole_rows(0, rows)).unwrap();
    let (before, depth) = (SheetState::of(&book, DATA), book.undo_depth());
    let key = pos(0, 0).col;
    for refused in [
        book.sort(DATA, whole_rows(1, rows), key, false),
        book.sort_filter(DATA, key, false),
    ] {
        assert!(matches!(refused, Err(EngineError::SortTooManyCells)));
    }
    assert_eq!(before.difference(&SheetState::of(&book, DATA)), None);
    assert_eq!(book.undo_depth(), depth);
}
