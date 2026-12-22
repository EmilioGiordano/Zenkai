use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use zenkai_engine::{Engine, Workbook};
use zenkai_grid::GridCell;
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

use crate::document::read_cells;

// Counted in cells so the copy stays small whatever the sheet shape: a few tens of megabytes
// at most, dropped when the batch ends.
const STALE_CELL_BUDGET: u64 = 120_000;

// A few cells pointing at huge text would still make the copy large, so the text copied is
// capped too.
const STALE_TEXT_BYTE_BUDGET: usize = 8 * 1024 * 1024;

// What the grid needs of a sheet, as it was before an edit batch took the write lock.
// The engine recalculates in place with no way to yield, so this copy is the only thing
// that can answer reads of rows the grid never loaded until the batch ends. It covers a
// window of rows around the viewport, not the whole sheet.
pub struct StaleView {
    sheet: SheetId,
    formulas: bool,
    covered: Vec<Range>,
    cells: HashMap<CellPos, GridCell>,
}

pub struct StaleRequest {
    pub slot: Arc<StaleSlot>,
    pub sheet: SheetId,
    pub formulas: bool,
    pub viewport: Vec<Range>,
}

// A document whose last batch held the write lock this long gets a copy before the next one;
// faster ones never pay the cell reads.
pub const SLOW_BATCH: Duration = Duration::from_millis(100);

// The edit waits for the copy, so the rows around the screen may take this part of the time
// the last batch held the lock: a filter of a tenth of a second is not kept waiting several times that by reading the
// whole budget of cells, and a recalculation of seconds still gets all of it.
const COPY_SHARE_OF_LAST_BATCH: u32 = 8;

#[derive(Default)]
pub struct StaleSlot {
    view: Mutex<Option<Arc<StaleView>>>,
    last_hold_micros: AtomicU64,
}

impl StaleSlot {
    pub fn record_hold(&self, held: Duration) {
        let micros = held.as_micros().min(u128::from(u64::MAX)) as u64;
        self.last_hold_micros.store(micros, Ordering::Relaxed);
    }

    fn last_hold(&self) -> Duration {
        Duration::from_micros(self.last_hold_micros.load(Ordering::Relaxed))
    }

    pub fn last_batch_was_slow(&self) -> bool {
        self.last_hold() >= SLOW_BATCH
    }

    pub fn copy_time(&self) -> Duration {
        self.last_hold() / COPY_SHARE_OF_LAST_BATCH
    }

    pub fn current(&self) -> Option<Arc<StaleView>> {
        self.view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn clear(&self) {
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn publish(&self, view: StaleView) {
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(view));
    }
}

impl StaleRequest {
    // Runs on the batch thread under a read lock, before the write lock is taken, so the
    // copy is published by the time any reader finds the workbook busy.
    pub fn publish_from(&self, workbook: &Workbook, time: Duration) {
        let windows = window_around(&self.viewport, workbook.used_end(self.sheet));
        let (covered, cells) = copy_within_budget(
            workbook,
            self.sheet,
            self.formulas,
            &self.viewport,
            &windows,
            time,
        );
        self.slot.publish(StaleView {
            sheet: self.sheet,
            formulas: self.formulas,
            covered,
            cells,
        });
    }
}

impl StaleView {
    // The cells of `ranges` the copy holds, with the part of `ranges` it covers. Anything
    // outside that part is unknown, not blank, so the caller must not treat it as deleted.
    pub fn cells_in(
        &self,
        sheet: SheetId,
        formulas: bool,
        ranges: &[Range],
    ) -> Option<(HashMap<CellPos, GridCell>, Vec<Range>)> {
        if sheet != self.sheet || formulas != self.formulas {
            return None;
        }
        let covered: Vec<Range> = ranges
            .iter()
            .flat_map(|range| {
                self.covered
                    .iter()
                    .filter_map(|covered| range.intersection(covered))
            })
            .collect();
        if covered.is_empty() {
            return None;
        }
        let cells = covered
            .iter()
            .flat_map(Range::positions)
            .filter_map(|pos| Some((pos, self.cells.get(&pos)?.clone())))
            .collect();
        Some((cells, covered))
    }
}

// Every range grows by as many rows each way as the budget allows, then is cut at the used
// area like a live read. Ranges of the same columns whose windows touch share one window, so
// a view a filter splits into many ranges reads each row once and the budget counts the cells
// really read. Each entry is the viewport of a window (its ranges' hull) and the window.
fn window_around(viewport: &[Range], used_end: CellPos) -> Vec<(Range, Range)> {
    let mut sorted = viewport.to_vec();
    sorted.sort_unstable_by_key(|range| (range.start.col, range.end.col, range.start.row));
    let viewport_cells: u64 = sorted.iter().map(Range::cell_count).sum();
    let read_beyond_viewport = |margin: i64| {
        let cells: u64 = grown(&sorted, margin).iter().map(Block::cell_count).sum();
        cells.saturating_sub(viewport_cells)
    };
    let (mut fits, mut widest) = (0, i64::try_from(STALE_CELL_BUDGET / 2).unwrap_or(i64::MAX));
    while fits < widest {
        let margin = fits + (widest - fits + 1) / 2;
        if read_beyond_viewport(margin) <= STALE_CELL_BUDGET {
            fits = margin;
        } else {
            widest = margin - 1;
        }
    }
    let limit = CellPos::new(used_end.row.offset(1), used_end.col.offset(1));
    grown(&sorted, fits)
        .into_iter()
        .filter_map(|block| Some((block.viewport, block.window().clip_to(limit)?)))
        .collect()
}

// The rows of a window before the cut at the used area; they may pass the sheet's edges.
struct Block {
    viewport: Range,
    first_row: i64,
    last_row: i64,
}

impl Block {
    fn window(&self) -> Range {
        Range::new(
            CellPos::new(RowIdx::clamped(self.first_row), self.viewport.start.col),
            CellPos::new(RowIdx::clamped(self.last_row), self.viewport.end.col),
        )
    }

    fn cell_count(&self) -> u64 {
        u64::from(self.viewport.cols()) * (self.last_row - self.first_row + 1).unsigned_abs()
    }
}

// `sorted` is by columns, then first row.
fn grown(sorted: &[Range], margin: i64) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    for range in sorted {
        let first_row = i64::from(range.start.row.get()) - margin;
        let last_row = i64::from(range.end.row.get()) + margin;
        match blocks.last_mut() {
            Some(block)
                if block.viewport.start.col == range.start.col
                    && block.viewport.end.col == range.end.col
                    && first_row <= block.last_row + 1 =>
            {
                block.last_row = block.last_row.max(last_row);
                block.viewport.end.row = block.viewport.end.row.max(range.end.row);
            }
            _ => blocks.push(Block {
                viewport: *range,
                first_row,
                last_row,
            }),
        }
    }
    blocks
}

fn row_of(window: Range, row: u32) -> Range {
    let row = RowIdx::clamped(i64::from(row));
    Range::new(
        CellPos::new(row, window.start.col),
        CellPos::new(row, window.end.col),
    )
}

// The rows of `window` by distance from the middle of the viewport, alternating below and
// above, so what is nearest the screen is copied first.
fn rows_outward(viewport: Range, window: Range) -> impl Iterator<Item = u32> {
    let (first, last) = (window.start.row.get(), window.end.row.get());
    let middle = ((viewport.start.row.get() + viewport.end.row.get()) / 2).clamp(first, last);
    let reach = (last - middle).max(middle - first);
    (0..=reach).flat_map(move |distance| {
        let below = middle.checked_add(distance).filter(|row| *row <= last);
        let above = middle
            .checked_sub(distance)
            .filter(|row| distance > 0 && *row >= first);
        [below, above].into_iter().flatten()
    })
}

// The rows of `window` some range of its viewport shows, in order.
fn rows_on_screen(ranges: &[Range], viewport: Range, window: Range) -> Vec<u32> {
    let (first, last) = (window.start.row.get(), window.end.row.get());
    let mut rows: Vec<u32> = ranges
        .iter()
        .filter(|range| {
            range.start.col == viewport.start.col
                && range.end.col == viewport.end.col
                && viewport.contains(range.start)
        })
        .flat_map(|range| range.start.row.get().max(first)..=range.end.row.get().min(last))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

fn runs(mut rows: Vec<u32>) -> Vec<(u32, u32)> {
    rows.sort_unstable();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for row in rows {
        match runs.last_mut() {
            Some((_, last)) if row == *last + 1 => *last = row,
            _ => runs.push((row, row)),
        }
    }
    runs
}

// Copies the rows on screen and then the rest of the windows, which stops once `margin_time`
// is over. Each pass goes one row at a time, a window after another in turn, and the copy ends
// before the row that would pass the text budget. The rows copied are the ranges reported as
// covered.
fn copy_within_budget(
    workbook: &Workbook,
    sheet: SheetId,
    formulas: bool,
    viewport: &[Range],
    windows: &[(Range, Range)],
    margin_time: Duration,
) -> (Vec<Range>, HashMap<CellPos, GridCell>) {
    let started = Instant::now();
    let (on_screen, margin): (Vec<Vec<u32>>, Vec<Vec<u32>>) = windows
        .iter()
        .map(|(shown, window)| {
            let on_screen = rows_on_screen(viewport, *shown, *window);
            rows_outward(*shown, *window)
                .partition::<Vec<u32>, _>(|row| on_screen.binary_search(row).is_ok())
        })
        .unzip();
    let mut copied: Vec<Vec<u32>> = vec![Vec::new(); windows.len()];
    let mut cells = HashMap::new();
    let mut bytes = 0usize;
    'copy: for (rows, time) in [(on_screen, Duration::MAX), (margin, margin_time)] {
        for step in 0..rows.iter().map(Vec::len).max().unwrap_or(0) {
            if started.elapsed() >= time {
                break 'copy;
            }
            for (index, rows) in rows.iter().enumerate() {
                let Some(&row) = rows.get(step) else { continue };
                let row_cells =
                    read_cells(workbook, sheet, &[row_of(windows[index].1, row)], formulas);
                let row_bytes: usize = row_cells.values().map(|cell| cell.text.len()).sum();
                if bytes + row_bytes > STALE_TEXT_BYTE_BUDGET {
                    break 'copy;
                }
                bytes += row_bytes;
                cells.extend(row_cells);
                copied[index].push(row);
            }
        }
    }
    let covered = windows
        .iter()
        .zip(copied)
        .flat_map(|((_, window), rows)| {
            runs(rows).into_iter().map(|(first, last)| {
                Range::new(row_of(*window, first).start, row_of(*window, last).end)
            })
        })
        .collect();
    (covered, cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, Edit, run_batch_serving};
    use crate::spaces::SpaceId;
    use proptest::prelude::*;
    use std::sync::mpsc;
    use zenkai_types::{ColIdx, RowIdx, WorkbookId};

    fn pos(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn at(row: u32, col: u16) -> CellPos {
        CellPos::new(
            RowIdx::clamped(i64::from(row)),
            ColIdx::clamped(i64::from(col)),
        )
    }

    fn set(row: u32, col: u16, text: &str) -> Edit {
        let text = text.to_string();
        Box::new(move |workbook| workbook.set_inputs(SheetId(0), at(row, col), &[vec![text]]))
    }

    fn workbook_with_column(rows: u32, text: &str) -> Workbook {
        let mut workbook = Workbook::new_empty().unwrap();
        let column: Vec<Vec<String>> = (0..rows).map(|_| vec![text.to_string()]).collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &column)
            .unwrap();
        workbook.warm_used_areas();
        workbook
    }

    fn request(slot: &Arc<StaleSlot>, viewport: &str) -> StaleRequest {
        StaleRequest {
            slot: Arc::clone(slot),
            sheet: SheetId(0),
            formulas: false,
            viewport: vec![range(viewport)],
        }
    }

    #[test]
    fn the_window_grows_by_rows_and_stops_at_the_used_area() {
        let window = window_around(&[range("A1000:C1050")], pos("C5000"));
        assert_eq!(window.len(), 1);
        let area = window[0].1;
        assert_eq!(area.start, pos("A1"));
        assert_eq!(area.end.col, pos("C1").col);
        assert!(area.end.row.get() <= 5001);
    }

    #[test]
    fn the_window_never_exceeds_the_cell_budget_by_much() {
        let viewport = [range("A100000:Z100050")];
        let window = window_around(&viewport, pos("Z900000"));
        let cells: u64 = window.iter().map(|(_, area)| area.cell_count()).sum();
        let viewport_cells: u64 = viewport.iter().map(Range::cell_count).sum();
        assert!(cells <= STALE_CELL_BUDGET + viewport_cells);
    }

    fn window_around_per_range(viewport: &[Range], used_end: CellPos) -> Vec<(Range, Range)> {
        let columns: u64 = viewport
            .iter()
            .map(|range| u64::from(range.cols()))
            .sum::<u64>()
            .max(1);
        let margin = (STALE_CELL_BUDGET / columns / 2).min(i64::MAX as u64) as i64;
        let limit = CellPos::new(used_end.row.offset(1), used_end.col.offset(1));
        viewport
            .iter()
            .filter_map(|range| {
                let window = Range::new(
                    CellPos::new(range.start.row.offset(-margin), range.start.col),
                    CellPos::new(range.end.row.offset(margin), range.end.col),
                )
                .clip_to(limit)?;
                Some((*range, window))
            })
            .collect()
    }

    fn same_columns(a: &Range, b: &Range) -> bool {
        a.start.col == b.start.col && a.end.col == b.end.col
    }

    #[test]
    fn a_view_split_in_many_ranges_gets_one_window_and_a_margin_by_distinct_columns() {
        let rows: Vec<Range> = (0..150)
            .map(|step| {
                let row = 100_000 + step * 20;
                range(&format!("A{row}:O{row}"))
            })
            .collect();
        let windows = window_around(&rows, pos("O900000"));
        assert_eq!(windows.len(), 1);
        let (viewport, window) = windows[0];
        assert_eq!(viewport, range("A100000:O102980"));
        let old_margin = STALE_CELL_BUDGET / (150 * 15) / 2;
        assert!(u64::from(viewport.start.row.get() - window.start.row.get()) > old_margin);
        let shown: u64 = rows.iter().map(Range::cell_count).sum();
        assert!(window.cell_count() <= STALE_CELL_BUDGET + shown);
    }

    #[test]
    fn ranges_of_other_columns_keep_their_own_windows() {
        let windows = window_around(&[range("A100:B110"), range("C100:F110")], pos("F900"));
        assert_eq!(windows.len(), 2);
        assert!(windows.iter().all(|(viewport, window)| {
            same_columns(viewport, window) && window.contains(viewport.start)
        }));
    }

    #[test]
    fn windows_too_far_apart_to_touch_stay_apart_within_the_budget() {
        let far = [range("A1000:Z1010"), range("A900000:Z900010")];
        let windows = window_around(&far, pos("Z1000000"));
        assert_eq!(windows.len(), 2);
        let cells: u64 = windows.iter().map(|(_, window)| window.cell_count()).sum();
        let viewport_cells: u64 = far.iter().map(Range::cell_count).sum();
        assert!(cells <= STALE_CELL_BUDGET + viewport_cells);
    }

    // The ranges a view splits into share their columns or have none in common.
    fn view_ranges() -> impl Strategy<Value = Vec<Range>> {
        const SPANS: [(u16, u16); 4] = [(0, 1), (2, 2), (3, 5), (7, 8)];
        proptest::collection::vec(
            (0u32..200_000, 0u32..60, 0..SPANS.len()).prop_map(|(row, height, span)| {
                let (first, last) = SPANS[span];
                Range::new(at(row, first), at(row + height, last))
            }),
            0..14,
        )
    }

    proptest! {
        #[test]
        fn one_range_gets_the_window_it_always_got(
            row in 0u32..1_000_000,
            height in 0u32..200,
            col in 0u16..30,
            width in 0u16..30,
            end_row in 0u32..1_048_000,
            end_col in 0u16..60,
        ) {
            let viewport = [Range::new(at(row, col), at(row + height, col + width))];
            let used_end = at(end_row, end_col);
            prop_assert_eq!(
                window_around(&viewport, used_end),
                window_around_per_range(&viewport, used_end)
            );
        }

        #[test]
        fn merged_windows_cover_what_each_range_got_and_stay_in_the_budget(
            viewport in view_ranges(),
            end_row in 0u32..300_000,
            end_col in 0u16..12,
        ) {
            let used_end = at(end_row, end_col);
            let windows = window_around(&viewport, used_end);
            for (_, old) in window_around_per_range(&viewport, used_end) {
                let covered = windows.iter().any(|(_, new)| {
                    same_columns(new, &old)
                        && new.start.row <= old.start.row
                        && new.end.row >= old.end.row
                });
                prop_assert!(covered);
            }
            for (index, (_, window)) in windows.iter().enumerate() {
                for (_, other) in &windows[index + 1..] {
                    prop_assert!(!same_columns(window, other) || !window.intersects(other));
                }
            }
            let cells: u64 = windows.iter().map(|(_, window)| window.cell_count()).sum();
            let viewport_cells: u64 = viewport.iter().map(Range::cell_count).sum();
            prop_assert!(cells <= STALE_CELL_BUDGET + viewport_cells);
        }
    }

    #[test]
    fn huge_text_shrinks_the_covered_rows_and_keeps_the_copy_under_the_byte_budget() {
        let workbook = workbook_with_column(600, &"x".repeat(20_000));
        let slot = Arc::new(StaleSlot::default());
        request(&slot, "A290:A310").publish_from(&workbook, Duration::MAX);
        let view = slot.current().unwrap();
        let bytes: usize = view.cells.values().map(|cell| cell.text.len()).sum();
        assert!(bytes <= STALE_TEXT_BYTE_BUDGET);
        let covered = view.covered[0];
        assert!(covered.contains(pos("A300")));
        assert!(!covered.contains(pos("A1")) && !covered.contains(pos("A600")));
        let (cells, reported) = view
            .cells_in(SheetId(0), false, &[range("A1:A600")])
            .unwrap();
        assert!(reported.iter().all(|r| covered.intersection(r) == Some(*r)));
        assert!(cells.keys().all(|at| covered.contains(*at)));
    }

    #[test]
    fn rows_are_visited_outward_from_the_middle_of_the_viewport() {
        let rows: Vec<u32> = rows_outward(range("A8:A12"), range("A1:A20")).collect();
        assert_eq!(&rows[..5], &[9, 10, 8, 11, 7]);
        assert_eq!(rows.len(), 20);
    }

    #[test]
    fn a_range_outside_the_window_is_unknown_not_blank() {
        let workbook = workbook_with_column(50, "old");
        let slot = Arc::new(StaleSlot::default());
        request(&slot, "A1:A10").publish_from(&workbook, Duration::MAX);
        let view = slot.current().unwrap();
        let (cells, covered) = view
            .cells_in(
                SheetId(0),
                false,
                &[range("A1:A10"), range("A900000:A900010")],
            )
            .unwrap();
        assert_eq!(cells[&pos("A5")].text.as_ref(), "old");
        assert!(covered.iter().all(|r| !r.contains(pos("A900005"))));
        assert!(
            view.cells_in(SheetId(0), false, &[range("A900000:A900010")])
                .is_none()
        );
    }

    #[test]
    fn a_copy_made_for_another_sheet_or_view_is_not_served() {
        let workbook = workbook_with_column(5, "old");
        let slot = Arc::new(StaleSlot::default());
        request(&slot, "A1:A5").publish_from(&workbook, Duration::MAX);
        let view = slot.current().unwrap();
        assert!(
            view.cells_in(SheetId(1), false, &[range("A1:A5")])
                .is_none()
        );
        assert!(view.cells_in(SheetId(0), true, &[range("A1:A5")]).is_none());
    }

    #[test]
    fn rows_the_grid_never_loaded_read_their_old_values_during_a_slow_batch() {
        let rows = 3_000;
        let mut document = Document::new(
            WorkbookId(0),
            SpaceId(0),
            1,
            workbook_with_column(rows, "old"),
            None,
            Vec::new(),
        );
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        document.queue_in_test(Box::new(move |workbook| {
            let all_new: Vec<Vec<String>> = (0..rows).map(|_| vec!["new".to_string()]).collect();
            workbook.set_inputs(SheetId(0), CellPos::default(), &all_new)?;
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            Ok(())
        }));
        let generation = document.generation();
        let (shared, edits) = document.take_batch().unwrap();
        let slot = document.stale_slot();
        // Long enough for the copy to cover every row, however slow the machine.
        slot.record_hold(Duration::from_secs(3600));
        let batch = std::thread::spawn({
            let request = request(&slot, "A1:A40");
            move || run_batch_serving(&shared, edits, Some(request))
        });
        started_rx.recv().unwrap();

        assert!(document.workbook().is_none());
        let unloaded = range("A2000:A2100");
        for _ in 0..20 {
            let (cells, covered) = document.stale_cells(&[unloaded], false).unwrap();
            assert_eq!(covered, vec![unloaded]);
            assert_eq!(cells.len(), 101);
            assert!(cells.values().all(|cell| cell.text.as_ref() == "old"));
        }

        release_tx.send(()).unwrap();
        assert!(batch.join().unwrap().is_empty());
        assert!(document.finish_batch(generation));
        assert!(document.stale_cells(&[unloaded], false).is_none());
        let live = document.cells(&[unloaded], false).unwrap();
        assert!(live.values().all(|cell| cell.text.as_ref() == "new"));
    }

    fn run_with_copy(slot: &Arc<StaleSlot>, edit: Edit) {
        let shared = std::sync::RwLock::new(workbook_with_column(3, "old"));
        assert!(run_batch_serving(&shared, vec![edit], Some(request(slot, "A1:A3"))).is_empty());
    }

    #[test]
    fn a_document_with_no_slow_batch_yet_builds_no_copy() {
        let slot = Arc::new(StaleSlot::default());
        assert!(!slot.last_batch_was_slow());
        let seen = Arc::clone(&slot);
        run_with_copy(
            &slot,
            Box::new(move |_| {
                assert!(seen.current().is_none());
                Ok(())
            }),
        );
    }

    #[test]
    fn a_fast_batch_keeps_the_next_one_copy_free() {
        let slot = Arc::new(StaleSlot::default());
        slot.record_hold(SLOW_BATCH);
        slot.record_hold(SLOW_BATCH / 2);
        assert!(!slot.last_batch_was_slow());
    }

    #[test]
    fn a_slow_batch_makes_the_next_one_build_a_copy() {
        let slot = Arc::new(StaleSlot::default());
        slot.record_hold(SLOW_BATCH);
        assert!(slot.last_batch_was_slow());
        let seen = Arc::clone(&slot);
        run_with_copy(
            &slot,
            Box::new(move |_| {
                assert!(seen.current().is_some());
                Ok(())
            }),
        );
    }

    #[test]
    fn a_copy_out_of_time_still_holds_every_row_on_screen() {
        let workbook = workbook_with_column(600, "old");
        let slot = Arc::new(StaleSlot::default());
        request(&slot, "A290:A310").publish_from(&workbook, Duration::ZERO);
        let view = slot.current().unwrap();
        assert_eq!(view.covered, [range("A290:A310")]);
        assert_eq!(view.cells.len(), 21);
    }

    // As a filter splits a screen: the rows between are hidden, so they count as margin.
    #[test]
    fn a_copy_out_of_time_holds_only_the_shown_rows_of_a_split_screen() {
        let workbook = workbook_with_column(600, "old");
        let slot = Arc::new(StaleSlot::default());
        let shown = [range("A100:A102"), range("A150"), range("A400:A401")];
        let split = StaleRequest {
            viewport: shown.to_vec(),
            ..request(&slot, "A1")
        };
        split.publish_from(&workbook, Duration::ZERO);
        let view = slot.current().unwrap();
        assert_eq!(view.covered, shown);
        assert_eq!(view.cells.len(), 6);
        split.publish_from(&workbook, Duration::MAX);
        // A window ends one row past the used area.
        assert_eq!(slot.current().unwrap().covered, [range("A1:A601")]);
    }

    #[test]
    fn the_time_for_a_copy_follows_the_last_batch() {
        let slot = StaleSlot::default();
        slot.record_hold(SLOW_BATCH);
        assert_eq!(slot.copy_time(), SLOW_BATCH / COPY_SHARE_OF_LAST_BATCH);
        slot.record_hold(SLOW_BATCH * 100);
        assert_eq!(
            slot.copy_time(),
            SLOW_BATCH * 100 / COPY_SHARE_OF_LAST_BATCH
        );
    }

    #[test]
    fn a_batch_records_how_long_it_held_the_lock() {
        let slot = Arc::new(StaleSlot::default());
        run_with_copy(
            &slot,
            Box::new(|_| {
                std::thread::sleep(SLOW_BATCH);
                Ok(())
            }),
        );
        assert!(slot.last_batch_was_slow());
    }

    #[test]
    fn a_batch_without_a_request_publishes_nothing() {
        let mut document = Document::new(
            WorkbookId(0),
            SpaceId(0),
            1,
            workbook_with_column(3, "old"),
            None,
            Vec::new(),
        );
        document.queue_in_test(set(0, 0, "new"));
        let (shared, edits) = document.take_batch().unwrap();
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        assert!(document.stale_slot().current().is_none());
    }

    fn all_text(workbook: &Workbook) -> HashMap<CellPos, String> {
        let end = workbook.used_end(SheetId(0));
        let everything = Range::new(CellPos::default(), end);
        read_cells(workbook, SheetId(0), &[everything], false)
            .into_iter()
            .map(|(pos, cell)| (pos, cell.text.to_string()))
            .collect()
    }

    fn typed() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("1".to_string()),
            Just("hello".to_string()),
            Just("=A1+1".to_string()),
            Just("=SUM(A1:A5)".to_string()),
            Just("".to_string()),
        ]
    }

    proptest! {
        #[test]
        fn batches_with_a_published_copy_end_where_a_sequential_run_does(
            edits in proptest::collection::vec((0u32..12, 0u16..3, typed()), 1..24),
            cuts in proptest::collection::vec(1usize..6, 1..8),
        ) {
            let mut sequential = Workbook::new_empty().unwrap();
            for (row, col, text) in &edits {
                sequential.set_inputs(SheetId(0), at(*row, *col), &[vec![text.clone()]]).unwrap();
            }

            let shared = std::sync::RwLock::new(Workbook::new_empty().unwrap());
            let slot = Arc::new(StaleSlot::default());
            let mut rest = edits.as_slice();
            for cut in cuts.iter().cycle() {
                if rest.is_empty() {
                    break;
                }
                let (now, later) = rest.split_at((*cut).min(rest.len()));
                rest = later;
                let batch: Vec<Edit> = now
                    .iter()
                    .map(|(row, col, text)| set(*row, *col, text))
                    .collect();
                prop_assert!(run_batch_serving(&shared, batch, Some(request(&slot, "A1:C12"))).is_empty());
                slot.clear();
            }
            let batched = shared.read().unwrap();
            prop_assert_eq!(all_text(&batched), all_text(&sequential));
        }
    }
}
