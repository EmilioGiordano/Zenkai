use std::path::Path;

use proptest::prelude::*;

use super::DATA;
use super::package::{UNTOUCHED, parts};
use super::sheets::case;
use super::state::{SheetState, first_difference};
use crate::error::EngineError;
use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

fn reopened(path: &Path) -> SheetState {
    SheetState::of(&open_xlsx(path).unwrap().workbook, DATA)
}

// As the app does: each attempt can find one more sheet whose rows cannot be copied from the
// file, and the next one writes it whole.
fn save_copy(book: &Workbook, path: &Path) {
    let save = || save_xlsx(book.save_snapshot(path, SaveTarget::Copy).unwrap());
    let mut written = save();
    for _ in 0..=book.sheets().len() {
        if !matches!(written, Err(EngineError::RowsNotCopied { .. })) {
            break;
        }
        written = save();
    }
    written.unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_sorted_sheet_reopens_the_same_from_either_way_to_save_it(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let source = parts(&std::fs::read(dir.path().join("book.xlsx")).unwrap());
        case.sort(&mut book).unwrap();
        let sorted = SheetState::of(&book, DATA);
        let (patched, whole) = (dir.path().join("patched.xlsx"), dir.path().join("whole.xlsx"));
        save_copy(&book, &patched);
        std::fs::write(&whole, book.to_xlsx().unwrap()).unwrap();
        if !case.holds_a_spill() {
            // Copied as it was, so the first save is the one that writes only what changed.
            let saved = parts(&std::fs::read(&patched).unwrap());
            prop_assert_eq!(saved.get(UNTOUCHED), source.get(UNTOUCHED));
        }
        for path in [&patched, &whole] {
            let reopened = reopened(path);
            prop_assert_eq!(sorted.cell_difference(&reopened), None, "{:?}", path);
            prop_assert_eq!(&sorted.rows, &reopened.rows, "{:?}", path);
        }
    }

    #[test]
    fn a_sort_is_undone_and_redone_after_a_rest(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let dump = dir.path().join("book.zkh");
        let mut book = case.open(dir.path());
        let before = SheetState::of_all(&book);
        let depth = book.undo_depth();
        case.sort(&mut book).unwrap();
        let after = SheetState::of_all(&book);
        if book.undo_depth() == depth {
            return Ok(());
        }
        let rest = |book: &Workbook| {
            let kept = book.hibernate(&dump).unwrap();
            Workbook::wake(&dump, &kept).unwrap()
        };
        let mut book = rest(&book);
        prop_assert_eq!(first_difference(&after, &SheetState::of_all(&book)), None);
        book.undo().unwrap();
        prop_assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
        let mut book = rest(&book);
        book.redo().unwrap();
        prop_assert_eq!(first_difference(&after, &SheetState::of_all(&book)), None);
    }
}
