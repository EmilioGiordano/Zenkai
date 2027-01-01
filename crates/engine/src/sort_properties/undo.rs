use proptest::prelude::*;

use super::DATA;
use super::package::Files;
use super::sheets::case;
use super::state::{SheetState, first_difference};
use crate::model::position;
use crate::workbook::Engine;

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn an_undone_sort_leaves_the_workbook_and_its_file_as_they_were(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let (before, file) = (SheetState::of_all(&book), Files::of(&book, dir.path()));
        let depth = book.undo_depth();
        case.sort(&mut book).unwrap();
        let (after, sorted_file) = (SheetState::of_all(&book), Files::of(&book, dir.path()));
        let changed = first_difference(&before, &after).is_some();
        prop_assert_eq!(book.undo_depth() - depth, usize::from(changed));
        if !changed {
            return Ok(());
        }
        for writes_files in [true, false] {
            book.undo().unwrap();
            prop_assert_eq!(book.undo_depth(), depth);
            prop_assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
            if writes_files {
                prop_assert_eq!(file.difference(&Files::of(&book, dir.path())), None);
            }
            book.redo().unwrap();
            prop_assert_eq!(first_difference(&after, &SheetState::of_all(&book)), None);
            if writes_files {
                prop_assert_eq!(sorted_file.difference(&Files::of(&book, dir.path())), None);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    // Another sort, by another column, or a cell of the range typed over. Not in a row without
    // cells, which the undo of the cell does not keep.
    #[test]
    fn two_edits_are_undone_and_redone_one_by_one(
        case in case(),
        sorts_again in any::<bool>(),
        typed in any::<prop::sample::Index>(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let first_depth = book.undo_depth();
        let mut states = vec![SheetState::of_all(&book)];
        case.sort(&mut book).unwrap();
        states.push(SheetState::of_all(&book));
        if sorts_again {
            case.by_the_next_column().sort(&mut book).unwrap();
        } else {
            let (rows, columns) = case.lines();
            let sorted = SheetState::of(&book, DATA);
            let inside = |(row, column): &&(i32, i32)| rows.contains(row) && columns.contains(column);
            let filled: Vec<_> = sorted.cells.keys().filter(inside).collect();
            let (row, column) = filled[typed.index(filled.len())];
            book.set_input(DATA, position(*row, *column), "77").unwrap();
        }
        states.push(SheetState::of_all(&book));
        // One that changed nothing left no step.
        states.dedup_by(|one, two| first_difference(one, two).is_none());
        prop_assert_eq!(book.undo_depth() - first_depth, states.len() - 1);
        for state in states.iter().rev().skip(1) {
            book.undo().unwrap();
            prop_assert_eq!(first_difference(state, &SheetState::of_all(&book)), None);
        }
        for state in states.iter().skip(1) {
            book.redo().unwrap();
            prop_assert_eq!(first_difference(state, &SheetState::of_all(&book)), None);
        }
    }
}
