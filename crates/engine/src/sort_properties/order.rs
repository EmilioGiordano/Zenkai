use std::collections::BTreeMap;

use proptest::prelude::*;
use zenkai_types::{CellPos, RowIdx};

use super::DATA;
use super::package::{Files, carried, expected_carried};
use super::reference::{landings, sorted_cells, without_results};
use super::sheets::case;
use super::state::SheetState;
use crate::workbook::Engine;

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_leaves_the_cells_a_plain_sort_of_the_rows_gives(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let before = SheetState::of(&book, DATA);
        case.sort(&mut book).unwrap();
        let mut after = SheetState::of(&book, DATA);
        let mut expected = before.clone();
        expected.cells = without_results(sorted_cells(&case, &before));
        after.cells = without_results(after.cells);
        prop_assert_eq!(expected.cell_difference(&after), None);
        prop_assert_eq!(&before.rows, &after.rows);
    }

    #[test]
    fn a_sort_takes_each_note_and_link_to_the_row_of_its_cell(case in case()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        prop_assert_eq!(carried(&Files::of(&book, dir.path()).patched), expected_carried(&case, |at| at));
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
        prop_assert_eq!(carried(&Files::of(&book, dir.path()).patched), expected_carried(&case, landed));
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
        // The filter remembers the last sort it was given.
        let around = |state: &SheetState| {
            let mut around = state.around.clone();
            if let Some(filter) = &mut around.auto_filter {
                filter.sort_state = None;
            }
            around
        };
        prop_assert_eq!(around(&before), around(&after));
        prop_assert_eq!(&before.rows, &after.rows);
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
    #![proptest_config(ProptestConfig { cases: 4, ..ProptestConfig::default() })]

    #[test]
    fn a_sort_over_many_rows_and_its_undo_leave_the_cells_expected(case in case()) {
        let case = case.over_many_rows();
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open(dir.path());
        let before = SheetState::of(&book, DATA);
        let depth = book.undo_depth();
        case.sort(&mut book).unwrap();
        let sorted = without_results(SheetState::of(&book, DATA).cells);
        let expected = without_results(sorted_cells(&case, &before));
        for (at, cell) in &expected {
            prop_assert_eq!(Some(cell), sorted.get(at), "{:?}", at);
        }
        prop_assert_eq!(sorted.len(), expected.len());
        if book.undo_depth() > depth {
            book.undo().unwrap();
            prop_assert_eq!(before.difference(&SheetState::of(&book, DATA)), None);
        }
    }
}
