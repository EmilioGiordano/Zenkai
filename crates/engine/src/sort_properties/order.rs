use std::collections::BTreeMap;

use proptest::prelude::*;
use zenkai_types::{CellPos, RowIdx};

use super::DATA;
use super::package::{Files, beside_cells, carried, expected_carried};
use super::reference::{landings, sorted_cells};
use super::sheets::{Width, case};
use super::state::{SheetState, without_results};
use crate::workbook::Engine;

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_leaves_the_sheet_a_plain_sort_of_the_rows_gives(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let before = SheetState::of(&book, DATA);
        case.sort(&mut book).unwrap();
        let after = SheetState::of(&book, DATA).without_what_follows();
        let expected = before.with_cells(sorted_cells(&case, &before)).without_what_follows();
        prop_assert_eq!(expected.difference(&after), None);
    }

    #[test]
    fn a_sort_takes_each_note_and_link_to_the_row_of_its_cell(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let before = Files::of(&book, dir.path());
        prop_assert_eq!(carried(&before.patched), expected_carried(&case, |at| at));
        let landings = landings(&case, &SheetState::of(&book, DATA));
        case.sort(&mut book).unwrap();
        let columns = case.range();
        let landed = |at: CellPos| {
            let in_range = (columns.start.col..=columns.end.col).contains(&at.col);
            let row = i32::try_from(at.row.get()).unwrap() + 1;
            match landings.get(&row).filter(|_| in_range) {
                Some(row) => CellPos::new(RowIdx::clamped(i64::from(*row) - 1), at.col),
                None => at,
            }
        };
        let after = Files::of(&book, dir.path());
        prop_assert_eq!(carried(&after.patched), expected_carried(&case, landed));
        prop_assert_eq!(beside_cells(&before.patched), beside_cells(&after.patched));
        prop_assert_eq!(beside_cells(&before.whole), beside_cells(&after.whole));
    }

    // Against the sheet itself, whatever order the sort gives its rows.
    #[test]
    fn a_sort_loses_no_row_and_changes_nothing_outside_its_range(case in case()) {
        let case = case.with_a_number_on_each_row();
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let others = SheetState::of_all(&book);
        let before = SheetState::of(&book, DATA);
        case.sort(&mut book).unwrap();
        let after = SheetState::of(&book, DATA);

        let (rows, columns) = case.lines();
        let inside = |row: &i32, column: &i32| rows.contains(row) && columns.contains(column);
        let outside = |state: &SheetState| {
            let mut cells = state.cells.clone();
            cells.retain(|(row, column), _| !inside(row, column));
            without_results(cells)
        };
        prop_assert_eq!(outside(&before), outside(&after));
        let (plain, sorted) = (before.clone(), after.clone());
        prop_assert_eq!(
            plain.without_what_follows().difference_beside_cells(&sorted.without_what_follows()),
            None
        );
        for (before, after) in others.iter().zip(SheetState::of_all(&book)).skip(1) {
            let of = |state: &SheetState| without_results(state.cells.clone());
            prop_assert_eq!(of(before), of(&after));
        }

        // By its number: how many cells are filled, their values and their formats.
        let contents = |state: &SheetState| {
            let mut by_number: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for row in rows.clone() {
                let number = &state.cells[&(row, *columns.end())].value;
                let cells = columns
                    .clone()
                    .map(|column| match state.cells.get(&(row, column)) {
                        Some(cell) if cell.formula.is_some() => format!("formula {:?}", cell.style),
                        Some(cell) => format!("{:?} {:?} {:?}", cell.value, cell.fonts, cell.style),
                        None => format!("Nothing None {:?}", state.slot_style(row, column)),
                    })
                    .collect();
                let repeated = by_number.insert(format!("{number:?}"), cells);
                assert_eq!(repeated, None);
            }
            by_number
        };
        prop_assert_eq!(contents(&before), contents(&after));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_over_many_rows_its_undo_and_its_redo_leave_the_sheet_expected(case in case()) {
        for width in [Width::AsGiven, Width::WholeRows] {
            let case = case.clone().over_many_rows(width);
            let dir = tempfile::tempdir().unwrap();
            let mut book = case.open(dir.path());
            let before = SheetState::of(&book, DATA);
            let depth = book.undo_depth();
            case.sort(&mut book).unwrap();
            let after = SheetState::of(&book, DATA);
            let expected = before.with_cells(sorted_cells(&case, &before)).without_what_follows();
            prop_assert_eq!(expected.difference(&after.clone().without_what_follows()), None);
            let changed = before.difference(&after).is_some();
            prop_assert_eq!(book.undo_depth() - depth, usize::from(changed));
            if changed {
                book.undo().unwrap();
                prop_assert_eq!(before.difference(&SheetState::of(&book, DATA)), None);
                book.redo().unwrap();
                prop_assert_eq!(after.difference(&SheetState::of(&book, DATA)), None);
            }
        }
    }
}
