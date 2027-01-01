use proptest::prelude::*;
use zenkai_types::{MAX_ROWS, Range};

use super::state::{SheetState, first_difference};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};

#[test]
fn a_sort_takes_the_most_cells_allowed_and_not_one_more() {
    let mut book = Workbook::new_empty().unwrap();
    let most = u32::try_from(MAX_FILL_CELLS).unwrap();
    for (row, text) in [(0, "3"), (most - 1, "1"), (most, "2")] {
        book.set_input(DATA, pos(row, 0), text).unwrap();
    }
    let inputs = |book: &Workbook| [0, 1, most - 1, most].map(|row| book.input(DATA, pos(row, 0)));
    let (before, depth) = (SheetState::of_all(&book), book.undo_depth());
    let key = pos(0, 0).col;

    let one_more = Range::new(pos(0, 0), pos(most, 0));
    assert!(matches!(
        book.sort(DATA, one_more, key, false),
        Err(EngineError::SortTooManyCells)
    ));
    assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
    assert_eq!(book.undo_depth(), depth);

    // Its first row is the header, so it takes one more.
    let one_more = Range::new(pos(0, 0), pos(most + 1, 0));
    book.toggle_auto_filter(DATA, one_more).unwrap();
    let filtered = SheetState::of_all(&book);
    assert!(matches!(
        book.sort_filter(DATA, key, false),
        Err(EngineError::SortTooManyCells)
    ));
    assert_eq!(
        first_difference(&filtered, &SheetState::of_all(&book)),
        None
    );
    assert_eq!(book.undo_depth(), depth + 1);
    book.undo().unwrap();

    let allowed = Range::new(pos(0, 0), pos(most - 1, 0));
    book.sort(DATA, allowed, key, false).unwrap();
    assert_eq!(inputs(&book), ["1", "3", "", "2"]);
    book.undo().unwrap();
    assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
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
                (Some(_), None) if matches!(edge, Edge::Top) => "=#REF!+1".to_string(),
                // As `FormulaCase::reading_upwards`: it reads a row below the last one.
                (Some(_), None) => continue,
            };
            prop_assert_eq!(book.input(DATA, pos(target, 1)), expected, "row {}", target + 1);
        }
        book.undo().unwrap();
        if keys.iter().enumerate().any(|(at, key)| at != *key as usize) {
            prop_assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
        }
    }
}
