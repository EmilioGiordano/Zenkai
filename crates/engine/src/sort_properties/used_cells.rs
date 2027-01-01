use proptest::prelude::*;
use zenkai_types::{MAX_ROWS, Range, StyleChange};

use super::package::Files;
use super::sheets::case_past_the_table;
use super::state::{SheetState, first_difference};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook};

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_past_the_used_cells_is_that_of_the_range_written_out(case in case_past_the_table()) {
        let case = case.asked_from_its_range();
        let (wide, narrow) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut asked, mut written_out) = (case.open(wide.path()), case.open(narrow.path()));
        let (before, file) = (SheetState::of_all(&asked), Files::of(&asked, wide.path()));
        let depth = asked.undo_depth();
        case.sort(&mut asked).unwrap();
        case.written_out().sort(&mut written_out).unwrap();
        let expected = SheetState::of_all(&written_out);
        prop_assert_eq!(first_difference(&expected, &SheetState::of_all(&asked)), None);
        let files = Files::of(&written_out, narrow.path());
        prop_assert_eq!(files.difference(&Files::of(&asked, wide.path())), None);

        prop_assert_eq!(asked.undo_depth(), written_out.undo_depth());
        if asked.undo_depth() == depth {
            return Ok(());
        }
        asked.undo().unwrap();
        prop_assert_eq!(first_difference(&before, &SheetState::of_all(&asked)), None);
        prop_assert_eq!(file.difference(&Files::of(&asked, wide.path())), None);
        asked.redo().unwrap();
        prop_assert_eq!(first_difference(&expected, &SheetState::of_all(&asked)), None);
    }
}

fn whole_columns(last: u16) -> Range {
    Range::new(pos(0, 0), pos(MAX_ROWS - 1, last))
}

fn column(book: &Workbook, rows: &[u32]) -> Vec<String> {
    let input = |row: &u32| book.input(DATA, pos(*row, 0));
    rows.iter().map(input).collect()
}

#[test]
fn a_whole_column_with_a_cell_in_its_last_row_is_sorted_and_undone() {
    let mut book = Workbook::new_empty().unwrap();
    let rows = [0, 1, MAX_ROWS - 1];
    for (row, text) in [(0, "3"), (MAX_ROWS - 1, "2")] {
        book.set_input(DATA, pos(row, 0), text).unwrap();
    }
    book.sort(DATA, whole_columns(0), pos(0, 0).col, false)
        .unwrap();
    assert_eq!(column(&book, &rows), ["2", "3", ""]);
    book.undo().unwrap();
    assert_eq!(column(&book, &rows), ["3", "", "2"]);
    book.redo().unwrap();
    assert_eq!(column(&book, &rows), ["2", "3", ""]);
}

#[test]
fn whole_columns_without_contents_are_sorted_to_nothing() {
    let mut book = Workbook::new_empty().unwrap();
    let blank = Range::new(pos(3, 0), pos(9, 1));
    book.apply_style(DATA, blank, StyleChange::Bold(true))
        .unwrap();
    let (before, depth) = (SheetState::of_all(&book), book.undo_depth());
    book.sort(DATA, whole_columns(1), pos(0, 0).col, true)
        .unwrap();
    assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
    assert_eq!(book.undo_depth(), depth);
}

// As Excel, which reads no row below the last one used. The title has the look of its column,
// which the rows below the data show too.
#[test]
fn the_look_of_the_rows_below_the_data_does_not_make_the_titles_data() {
    for range in [whole_columns(0), Range::new(pos(0, 0), pos(2, 0))] {
        let mut book = Workbook::new_empty().unwrap();
        for (row, text) in (0..).zip(["Zone", "pear", "fig"]) {
            book.set_input(DATA, pos(row, 0), text).unwrap();
        }
        book.apply_style(DATA, whole_columns(0), StyleChange::Bold(true))
            .unwrap();
        let names = Range::new(pos(1, 0), pos(2, 0));
        book.apply_style(DATA, names, StyleChange::Bold(false))
            .unwrap();
        book.sort(DATA, range, pos(0, 0).col, false).unwrap();
        assert_eq!(
            column(&book, &[0, 1, 2]),
            ["Zone", "fig", "pear"],
            "{range}"
        );
    }
}

#[test]
fn a_column_to_sort_by_outside_the_range_is_refused() {
    let mut book = Workbook::new_empty().unwrap();
    for (row, text) in (0..).zip(["3", "2", "1"]) {
        book.set_input(DATA, pos(row, 1), text).unwrap();
    }
    let refused = book.sort(DATA, whole_columns(0), pos(0, 1).col, false);
    assert!(matches!(refused, Err(EngineError::KeyColumnOutside(_))));
}
