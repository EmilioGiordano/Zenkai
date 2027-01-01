use proptest::prelude::*;

use super::package::Files;
use super::sheets::case;
use super::state::{SheetState, first_difference};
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
        let steps = book.undo_depth() - depth;
        prop_assert!(steps <= 1);
        if steps == 0 {
            prop_assert_eq!(first_difference(&before, &after), None);
            return Ok(());
        }
        for _ in 0..2 {
            book.undo().unwrap();
            prop_assert_eq!(book.undo_depth(), depth);
            prop_assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
            prop_assert_eq!(file.difference(&Files::of(&book, dir.path())), None);
            book.redo().unwrap();
            prop_assert_eq!(first_difference(&after, &SheetState::of_all(&book)), None);
            prop_assert_eq!(sorted_file.difference(&Files::of(&book, dir.path())), None);
        }
    }
}
