use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Contents, MAX_ROWS, Range, RowIdx, SheetId, StyleChange};

use super::{
    PARALLEL_CELLS, STEPS_PER_READ, SelectionStats, bands_of, cells_in, compute, compute_on,
    compute_small, end_in_steps, is_small, tally,
};

const SHEET: SheetId = SheetId(0);
const ROWS: u32 = 3_000;
const COLUMNS: u16 = 6;

fn pos(row: u32, col: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

// One cell after another, as the totals were made before they skipped the empty cells.
fn cell_by_cell(
    contents: &impl Fn(CellPos) -> Contents,
    area: Range,
    skipped: &[(RowIdx, RowIdx)],
) -> SelectionStats {
    let mut stats = SelectionStats::default();
    for at in area.positions() {
        let hidden = skipped
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&at.row));
        if !hidden {
            stats.add(contents(at));
        }
    }
    stats
}

fn merged(all: impl Iterator<Item = SelectionStats>) -> SelectionStats {
    all.fold(SelectionStats::default(), SelectionStats::merge)
}

// The order the sums had with a thread for each group of bands, in one thread.
fn as_before(
    workbook: &Workbook,
    areas: &[Range],
    skipped: &[(RowIdx, RowIdx)],
    workers: u32,
) -> SelectionStats {
    let end = workbook.used_end(SHEET);
    let clipped: Vec<Range> = areas.iter().filter_map(|area| area.clip_to(end)).collect();
    let contents = workbook.contents(SHEET).unwrap();
    let tally = |area: &Range| cell_by_cell(&contents, *area, skipped);
    if workers == 1 || cells_in(&clipped) < PARALLEL_CELLS {
        return merged(clipped.iter().map(tally));
    }
    let bands: Vec<Range> = clipped
        .iter()
        .flat_map(|area| bands_of(*area, workers))
        .collect();
    let per_thread = bands.len().div_ceil(workers as usize).max(1);
    merged(
        bands
            .chunks(per_thread)
            .map(|group| merged(group.iter().map(tally))),
    )
}

fn assert_same_bits(actual: SelectionStats, expected: SelectionStats) {
    let bits = |stats: SelectionStats| {
        (
            stats.count,
            stats.numbers,
            stats.sum.to_bits(),
            stats.min.map(f64::to_bits),
            stats.max.map(f64::to_bits),
        )
    };
    assert_eq!(bits(actual), bits(expected), "{actual:?} {expected:?}");
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => (-1e9..1e9_f64).prop_map(|n| n.to_string()),
        2 => (-1e-3..1e-3_f64).prop_map(|n| n.to_string()),
        1 => Just("text".to_string()),
        1 => Just("=1/0".to_string()),
        1 => Just("=0.1+0.2".to_string()),
        1 => Just("TRUE".to_string()),
        1 => Just("2026-12-27".to_string()),
    ]
}

fn cell() -> impl Strategy<Value = (u32, u16)> {
    (
        prop_oneof![3 => 0..40_u32, 2 => 0..ROWS],
        prop_oneof![9 => 0..COLUMNS, 1 => Just(COLUMNS + 3)],
    )
}

fn area() -> impl Strategy<Value = Range> {
    let last = pos(u32::MAX, u16::MAX);
    prop_oneof![
        3 => (cell(), cell()).prop_map(|(a, b)| Range::new(pos(a.0, a.1), pos(b.0, b.1))),
        2 => (0..COLUMNS, 0..COLUMNS)
            .prop_map(move |(a, b)| Range::new(pos(0, a), pos(last.row.get(), b))),
        1 => (0..ROWS, 0..40_u32)
            .prop_map(move |(row, more)| Range::new(pos(row, 0), pos(row + more, last.col.get()))),
        1 => Just(Range::new(pos(0, 0), last)),
    ]
}

// Sorted runs apart from one another, as a filter gives them.
fn skipped() -> impl Strategy<Value = Vec<(RowIdx, RowIdx)>> {
    prop::collection::vec((1..200_u32, 0..100_u32), 0..12).prop_map(|runs| {
        let mut next = 0;
        runs.into_iter()
            .map(|(shown, more)| {
                let first = next + shown;
                next = first + more + 1;
                (pos(first, 0).row, pos(first + more, 0).row)
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, ..ProptestConfig::default() })]

    #[test]
    fn totals_are_those_of_a_plain_loop_bit_by_bit(
        cells in prop::collection::vec((cell(), text()), 0..60),
        styled in cell(),
        areas in prop::collection::vec(area(), 1..4),
        skipped in skipped(),
    ) {
        let mut workbook = Workbook::new_empty().unwrap();
        for ((row, col), text) in &cells {
            workbook.set_input(SHEET, pos(*row, *col), text).unwrap();
        }
        let styled = Range::single(pos(styled.0, styled.1));
        workbook.apply_style(SHEET, styled, StyleChange::Bold(true)).unwrap();
        if is_small(&areas) {
            let small = compute_small(&workbook, SHEET, &areas, &skipped).unwrap();
            assert_same_bits(small, as_before(&workbook, &areas, &skipped, 1));
        }
        let shared = RwLock::new(workbook);
        for workers in [1, 2, 7, 16] {
            let running = AtomicBool::new(false);
            let made = compute_on(workers, &shared, SHEET, &areas, &skipped, &running, &|| {}).unwrap();
            let expected = as_before(&shared.read().unwrap(), &areas, &skipped, workers);
            assert_same_bits(made, expected);
        }
    }
}

fn whole_column() -> Range {
    Range::parse_a1("A1:A1048576").unwrap()
}

fn reaching_the_last_row() -> Workbook {
    let mut workbook = Workbook::new_empty().unwrap();
    for (cell, text) in [("A1", "1"), ("A1048576", "2")] {
        let cell = CellPos::parse_a1(cell).unwrap();
        workbook.set_input(SHEET, cell, text).unwrap();
    }
    workbook
}

#[test]
fn a_read_stops_after_its_steps_and_says_where_to_go_on() {
    let workbook = reaching_the_last_row();
    let rows = workbook.stored_rows(SHEET).unwrap();
    let mut stats = SelectionStats::default();
    let left = tally(&rows, whole_column(), &[], STEPS_PER_READ, &mut stats).unwrap();
    // The first row takes two steps, for itself and for its cell.
    assert_eq!(left.start, pos(STEPS_PER_READ as u32 - 1, 0));
    assert_eq!(left.end, whole_column().end);
    assert_eq!((stats.count, stats.sum), (1, 1.0));
}

#[test]
fn a_sheet_whose_end_is_not_known_is_walked_in_steps() {
    let shared = RwLock::new(reaching_the_last_row());
    let running = AtomicBool::new(false);
    let edits = AtomicUsize::new(0);
    let edit = || {
        let value = edits.fetch_add(1, Ordering::Relaxed).to_string();
        let mut workbook = shared
            .try_write()
            .expect("the walk lets go of the workbook between two reads");
        workbook.set_input(SHEET, pos(5, 1), &value).unwrap();
    };
    let end = end_in_steps(&shared, SHEET, &running, &edit).unwrap();
    assert_eq!(end, shared.read().unwrap().used_end(SHEET));
    assert_eq!(edits.into_inner(), reads_of_a_column());
}

// How many times one thread locks the workbook to read a column with two cells in it.
fn reads_of_a_column() -> usize {
    (MAX_ROWS as usize + 2).div_ceil(STEPS_PER_READ)
}

#[test]
fn the_workbook_is_free_for_an_edit_before_every_read() {
    let book = reaching_the_last_row();
    // Known before, so that every read counted is one of the cells.
    book.used_end(SHEET);
    let shared = RwLock::new(book);
    let running = AtomicBool::new(false);
    let edits = AtomicUsize::new(0);
    let edit = || {
        let value = edits.fetch_add(1, Ordering::Relaxed).to_string();
        let mut workbook = shared
            .try_write()
            .expect("the totals let go of the workbook between two reads");
        workbook.set_input(SHEET, pos(5, 1), &value).unwrap();
    };
    let column = [whole_column()];
    let stats = compute_on(1, &shared, SHEET, &column, &[], &running, &edit).unwrap();
    assert_eq!((stats.count, stats.sum), (2, 3.0));
    assert_eq!(edits.into_inner(), reads_of_a_column());
}

#[test]
fn a_cancel_ends_the_totals_before_the_next_read() {
    let book = reaching_the_last_row();
    // Known before, so that every read counted is one of the cells.
    book.used_end(SHEET);
    let shared = RwLock::new(book);
    let cancel = AtomicBool::new(false);
    let reads = AtomicUsize::new(0);
    let cancel_the_third = || {
        if reads.fetch_add(1, Ordering::Relaxed) == 2 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let column = [whole_column()];
    let stats = compute_on(1, &shared, SHEET, &column, &[], &cancel, &cancel_the_third);
    assert_eq!(stats, None);
    assert_eq!(reads.into_inner(), 3);
}

#[test]
fn a_cancel_ends_every_thread() {
    let shared = RwLock::new(reaching_the_last_row());
    let cancel = AtomicBool::new(true);
    assert_eq!(
        compute(&shared, SHEET, &[whole_column()], &[], &cancel),
        None
    );
}
