use proptest::prelude::*;
use zenkai_types::{MAX_ROWS, Range};

use super::state::{SheetState, first_difference};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::sort_range::MAX_SORT_CELLS;
use crate::workbook::{Engine, Workbook};

// A row above for the titles of a filter, as many cells as a sort takes, and one cell more.
#[test]
fn a_sort_takes_the_most_used_cells_allowed_and_not_one_more() {
    const COLUMNS: u32 = 1_000;
    let rows = u32::try_from(MAX_SORT_CELLS).unwrap() / COLUMNS;
    let mut book = Workbook::new_empty().unwrap();
    let cells: Vec<Vec<String>> = (1..=rows)
        .rev()
        .map(|number| vec![number.to_string(); COLUMNS as usize])
        .collect();
    book.set_inputs(DATA, pos(1, 0), &cells).unwrap();
    book.set_input(DATA, pos(rows + 1, 0), "0").unwrap();
    let last = u16::try_from(COLUMNS - 1).unwrap();
    let whole_columns = |first: u32| Range::new(pos(first, 0), pos(MAX_ROWS - 1, last));
    book.toggle_auto_filter(DATA, whole_columns(0)).unwrap();
    let (before, depth) = (SheetState::of(&book, DATA), book.undo_depth());

    let key = pos(0, 0).col;
    for refused in [
        book.sort(DATA, whole_columns(1), key, false),
        book.sort_filter(DATA, key, false),
    ] {
        assert!(matches!(refused, Err(EngineError::SortTooManyCells)));
    }
    assert_eq!(before.difference(&SheetState::of(&book, DATA)), None);
    assert_eq!(book.undo_depth(), depth);

    let allowed = Range::new(pos(1, 0), pos(rows, last));
    book.sort(DATA, allowed, key, false).unwrap();
    for (row, text) in [(1, "1"), (rows, "1000"), (rows + 1, "0")] {
        assert_eq!(book.input(DATA, pos(row, 0)), text, "row {row}");
    }
    book.undo().unwrap();
    assert_eq!(before.difference(&SheetState::of(&book, DATA)), None);
}

#[derive(Clone, Copy, Debug)]
enum Edge {
    Top,
    Bottom,
}

// Keys from 0, and how far the formulas read towards the edge.
fn edge_case() -> impl Strategy<Value = (Edge, Vec<u32>, u32)> {
    (
        prop::sample::select(vec![Edge::Top, Edge::Bottom]),
        2..20u32,
        1..20u32,
    )
        .prop_flat_map(|(edge, rows, distance)| {
            let keys = Just((0..rows).collect::<Vec<_>>()).prop_shuffle();
            (Just(edge), keys, Just(distance))
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_formula_keeps_its_distance_up_to_the_edge_of_the_sheet((edge, keys, distance) in edge_case()) {
        let rows = u32::try_from(keys.len()).unwrap();
        let first = match edge {
            Edge::Top => 0,
            Edge::Bottom => MAX_ROWS - rows,
        };
        // None past the edge. 1-based, as a formula writes it.
        let read = |row: u32| match edge {
            Edge::Top => (row + 1).checked_sub(distance).filter(|row| *row > 0),
            Edge::Bottom => Some(row + 1 + distance).filter(|row| *row <= MAX_ROWS),
        };
        let mut book = Workbook::new_empty().unwrap();
        for (row, key) in (first..).zip(&keys) {
            book.set_input(DATA, pos(row, 0), &key.to_string()).unwrap();
            if let Some(read) = read(row) {
                book.set_input(DATA, pos(row, 1), &format!("=C{read}+1")).unwrap();
            }
        }
        let before = SheetState::of_all(&book);
        let range = Range::new(pos(first, 0), pos(first + rows - 1, 1));
        book.sort(DATA, range, pos(0, 0).col, false).unwrap();
        for (source, key) in (first..).zip(&keys) {
            let target = first + key;
            let expected = match (read(source), read(target)) {
                (None, _) => String::new(),
                (Some(_), Some(read)) => format!("=C{read}+1"),
                (Some(_), None) => "=#REF!+1".to_string(),
            };
            prop_assert_eq!(book.input(DATA, pos(target, 1)), expected, "row {}", target + 1);
        }
        book.undo().unwrap();
        if keys.iter().enumerate().any(|(at, key)| at != *key as usize) {
            prop_assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
        }
    }
}
