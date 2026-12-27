use std::num::NonZero;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};

use crate::document::read_shared;
use zenkai_agent::status_summary::SummaryItem;
use zenkai_engine::{Engine, StoredRows, Workbook};
use zenkai_types::{CellPos, Contents, Range, RowIdx, SheetId};

// Below this many cells the threads cost more than the scan, which the UI thread can do.
const PARALLEL_CELLS: u64 = 5_000;
// Rows and cells looked at each time the workbook is locked: about a millisecond.
const STEPS_PER_READ: usize = 16 * 1024;
// The totals of the selection before stay this long while the new ones are made, so those that
// take a moment do not blink.
pub const OUTDATED_SHOWN: Duration = Duration::from_millis(100);

// The background jobs that make the totals: the last one asked for, and those cancelled that
// have not let go of the workbook yet.
#[derive(Default)]
pub struct StatsJobs {
    cancel: Arc<AtomicBool>,
    reading: Vec<Receiver<()>>,
    commands_waiting: usize,
}

// Dropped by its job once it no longer reads the workbook.
pub struct Reading {
    pub cancel: Arc<AtomicBool>,
    _done: Sender<()>,
}

pub struct Readers(Vec<Receiver<()>>);

impl StatsJobs {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    // The job before is cancelled. `None` while a command waits for the workbook.
    pub fn start(&mut self) -> Option<Reading> {
        self.cancel();
        self.reading.retain(|job| !job.is_closed());
        if self.commands_waiting > 0 {
            return None;
        }
        self.cancel = Arc::default();
        let (done, job) = async_channel::bounded(1);
        self.reading.push(job);
        Some(Reading {
            cancel: Arc::clone(&self.cancel),
            _done: done,
        })
    }

    // For a command that writes to the workbook on the UI thread, which cannot wait there. With
    // `Some` it runs once they have left and then calls `release`; no job starts until then.
    pub fn hold(&mut self) -> Option<Readers> {
        self.reading.retain(|job| !job.is_closed());
        if self.reading.is_empty() {
            return None;
        }
        self.cancel();
        self.commands_waiting += 1;
        Some(Readers(self.reading.clone()))
    }

    // Whether the totals can be made again.
    pub fn release(&mut self) -> bool {
        self.commands_waiting -= 1;
        self.commands_waiting == 0
    }
}

impl Readers {
    // Nothing is ever sent: the channel ends when its job drops the other side.
    pub async fn left(self) {
        for job in self.0 {
            while job.recv().await.is_ok() {}
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SelectionStats {
    pub count: u64,
    pub numbers: u64,
    pub sum: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl SelectionStats {
    fn add(&mut self, contents: Contents) {
        match contents {
            Contents::Empty => {}
            Contents::Number(n) => {
                self.count += 1;
                self.numbers += 1;
                self.sum += n;
                self.min = extreme(self.min, Some(n), f64::min);
                self.max = extreme(self.max, Some(n), f64::max);
            }
            Contents::NonNumeric => self.count += 1,
        }
    }

    fn merge(self, other: SelectionStats) -> SelectionStats {
        SelectionStats {
            count: self.count + other.count,
            numbers: self.numbers + other.numbers,
            sum: self.sum + other.sum,
            min: extreme(self.min, other.min, f64::min),
            max: extreme(self.max, other.max, f64::max),
        }
    }

    pub fn average(&self) -> Option<f64> {
        (self.numbers > 0).then(|| self.sum / self.numbers as f64)
    }

    // Count covers every non-empty cell, errors and text included; the rest need numbers.
    pub fn value(&self, item: SummaryItem) -> Option<f64> {
        match item {
            SummaryItem::Count => Some(self.count as f64),
            SummaryItem::Average => self.average(),
            SummaryItem::NumericalCount => (self.numbers > 0).then_some(self.numbers as f64),
            SummaryItem::Min => self.min,
            SummaryItem::Max => self.max,
            SummaryItem::Sum => (self.numbers > 0).then_some(self.sum),
        }
    }
}

fn extreme(a: Option<f64>, b: Option<f64>, pick: fn(f64, f64) -> f64) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(pick(a, b)),
        (a, b) => a.or(b),
    }
}

fn cells_in(areas: &[Range]) -> u64 {
    areas.iter().map(Range::cell_count).sum()
}

pub fn is_small(areas: &[Range]) -> bool {
    cells_in(areas) < PARALLEL_CELLS
}

// For a selection that `is_small`, on the UI thread.
// `skipped` are the runs of rows an AutoFilter hides, which the totals leave out as in Excel.
// A cell inside two areas counts twice, as in Excel.
pub fn compute_small(
    workbook: &Workbook,
    sheet: SheetId,
    areas: &[Range],
    skipped: &[(RowIdx, RowIdx)],
) -> Option<SelectionStats> {
    let rows = rows_of(workbook, sheet)?;
    let tallies = areas.iter().map(|area| {
        let mut stats = SelectionStats::default();
        tally(&rows, *area, skipped, usize::MAX, &mut stats);
        stats
    });
    Some(tallies.fold(SelectionStats::default(), SelectionStats::merge))
}

// The same totals for a selection of any size. The workbook is let go on the way, so an
// edit never waits for the whole selection, and the caller drops the totals if one came in
// between. `None` when cancelled or without the sheet.
pub fn compute(
    shared: &RwLock<Workbook>,
    sheet: SheetId,
    areas: &[Range],
    skipped: &[(RowIdx, RowIdx)],
    cancel: &AtomicBool,
) -> Option<SelectionStats> {
    let workers = thread::available_parallelism().map_or(1, NonZero::get) as u32;
    compute_on(workers, shared, sheet, areas, skipped, cancel, &|| {})
}

// `before_read` is called each time a thread is about to lock the workbook and holds no lock.
fn compute_on(
    workers: u32,
    shared: &RwLock<Workbook>,
    sheet: SheetId,
    areas: &[Range],
    skipped: &[(RowIdx, RowIdx)],
    cancel: &AtomicBool,
    before_read: &(impl Fn() + Sync),
) -> Option<SelectionStats> {
    let end = read_shared(shared).used_end(sheet);
    let clipped: Vec<Range> = areas.iter().filter_map(|area| area.clip_to(end)).collect();
    let tally_all = |bands: &[Range]| {
        bands
            .iter()
            .map(|band| tally_in_steps(shared, sheet, *band, skipped, cancel, before_read))
            .try_fold(SelectionStats::default(), |sum, stats| {
                Some(sum.merge(stats?))
            })
    };
    if workers == 1 || is_small(&clipped) {
        return tally_all(&clipped);
    }
    // A sum of decimals depends on the order it is made in: the bands and their groups follow
    // from the sheet and the machine alone, never from which thread ends first.
    let bands: Vec<Range> = clipped
        .iter()
        .flat_map(|area| bands_of(*area, workers))
        .collect();
    let tally_all = &tally_all;
    let per_thread = bands.len().div_ceil(workers as usize).max(1);
    thread::scope(|scope| {
        let handles: Vec<_> = bands
            .chunks(per_thread)
            .map(|group| scope.spawn(move || tally_all(group)))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .try_fold(SelectionStats::default(), |sum, stats| {
                Some(sum.merge(stats?))
            })
    })
}

fn rows_of(workbook: &Workbook, sheet: SheetId) -> Option<StoredRows<'_>> {
    workbook
        .stored_rows(sheet)
        .inspect_err(|error| tracing::debug!(%error, "a sheet that is gone has no totals"))
        .ok()
}

fn bands_of(area: Range, workers: u32) -> Vec<Range> {
    let band_rows = area.rows().div_ceil(workers);
    (0..workers)
        .filter_map(|band| {
            let first = area.start.row.get() + band * band_rows;
            (first <= area.end.row.get()).then(|| {
                let last = (first + band_rows - 1).min(area.end.row.get());
                Range::new(
                    CellPos::new(RowIdx::clamped(i64::from(first)), area.start.col),
                    CellPos::new(RowIdx::clamped(i64::from(last)), area.end.col),
                )
            })
        })
        .collect()
}

fn tally_in_steps(
    shared: &RwLock<Workbook>,
    sheet: SheetId,
    band: Range,
    skipped: &[(RowIdx, RowIdx)],
    cancel: &AtomicBool,
    before_read: &(impl Fn() + Sync),
) -> Option<SelectionStats> {
    let mut stats = SelectionStats::default();
    let mut left = Some(band);
    while let Some(area) = left {
        before_read();
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let workbook = read_shared(shared);
        // An edit may have held the workbook meanwhile, and it cancels.
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let rows = rows_of(&workbook, sheet)?;
        left = tally(&rows, area, skipped, STEPS_PER_READ, &mut stats);
    }
    Some(stats)
}

// Adds the cells of `area` to `stats` row by row until it looked at `steps` rows and cells, and
// gives the rows it did not reach.
fn tally(
    rows: &StoredRows<'_>,
    area: Range,
    skipped: &[(RowIdx, RowIdx)],
    steps: usize,
    stats: &mut SelectionStats,
) -> Option<Range> {
    let mut steps = steps;
    let mut row = area.start.row.get();
    while row <= area.end.row.get() {
        let at = RowIdx::clamped(i64::from(row));
        if steps == 0 {
            return Some(Range::new(CellPos::new(at, area.start.col), area.end));
        }
        steps -= 1;
        // The runs are sorted, so a row is found hidden by a binary search.
        let run = skipped.partition_point(|(_, last)| *last < at);
        if let Some((_, last)) = skipped.get(run).filter(|(first, _)| *first <= at) {
            row = last.get() + 1;
            continue;
        }
        let looked_at = rows.visit(at, area.start.col..=area.end.col, |contents| {
            stats.add(contents);
        });
        steps = steps.saturating_sub(looked_at);
        row += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computed(
        workbook: &RwLock<Workbook>,
        areas: &[Range],
        skipped: &[(RowIdx, RowIdx)],
    ) -> Option<SelectionStats> {
        let running = AtomicBool::new(false);
        compute(workbook, SheetId(0), areas, skipped, &running)
    }

    #[test]
    fn a_new_job_starts_at_once_and_cancels_the_one_before() {
        let mut jobs = StatsJobs::default();
        let first = jobs.start().unwrap();
        let second = jobs.start().unwrap();
        assert!(first.cancel.load(Ordering::Relaxed));
        assert!(!second.cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn a_command_waits_for_every_job_that_still_reads() {
        let mut jobs = StatsJobs::default();
        assert!(jobs.hold().is_none(), "nothing reads the workbook");
        let (first, second) = (jobs.start().unwrap(), jobs.start().unwrap());
        let readers = jobs.hold().unwrap();
        assert!(second.cancel.load(Ordering::Relaxed));
        assert!(jobs.start().is_none(), "the command goes first");
        assert!(readers.0.iter().all(|job| !job.is_closed()));
        drop((first, second));
        assert!(readers.0.iter().all(Receiver::is_closed));
        assert!(jobs.hold().is_none(), "the command can run");
        assert!(jobs.release());
        assert!(jobs.start().is_some());
    }

    #[test]
    fn a_small_selection_is_summed_without_threads() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=10).map(|n| vec![n.to_string()]).collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let stats = compute_small(
            &workbook,
            SheetId(0),
            &[Range::parse_a1("A1:A10").unwrap()],
            &[],
        )
        .unwrap();
        assert_eq!((stats.count, stats.sum), (10, 55.0));
    }

    fn tallied(cells: &[Contents]) -> SelectionStats {
        let mut stats = SelectionStats::default();
        cells.iter().for_each(|contents| stats.add(*contents));
        stats
    }

    #[test]
    fn numbers_text_and_errors_are_counted_like_excel() {
        let stats = tallied(&[
            Contents::Number(4.0),
            Contents::NonNumeric,
            Contents::Empty,
            Contents::Number(-2.0),
            Contents::NonNumeric,
        ]);
        let value = |item| stats.value(item);
        assert_eq!(value(SummaryItem::Count), Some(4.0));
        assert_eq!(value(SummaryItem::NumericalCount), Some(2.0));
        assert_eq!(value(SummaryItem::Sum), Some(2.0));
        assert_eq!(value(SummaryItem::Average), Some(1.0));
        assert_eq!(value(SummaryItem::Min), Some(-2.0));
        assert_eq!(value(SummaryItem::Max), Some(4.0));
    }

    #[test]
    fn without_numbers_only_count_has_a_value() {
        let stats = tallied(&[Contents::NonNumeric, Contents::Empty, Contents::NonNumeric]);
        assert_eq!(stats.value(SummaryItem::Count), Some(2.0));
        for item in [
            SummaryItem::Average,
            SummaryItem::NumericalCount,
            SummaryItem::Min,
            SummaryItem::Max,
            SummaryItem::Sum,
        ] {
            assert_eq!(stats.value(item), None, "{item:?}");
        }
    }

    #[test]
    fn an_empty_selection_has_no_values() {
        let stats = tallied(&[Contents::Empty, Contents::Empty]);
        assert_eq!(stats.value(SummaryItem::Count), Some(0.0));
        assert_eq!(stats.value(SummaryItem::Min), None);
    }

    #[test]
    fn bands_merge_their_extremes() {
        let low = tallied(&[Contents::Number(3.0), Contents::Number(5.0)]);
        let high = tallied(&[Contents::Number(-1.0), Contents::NonNumeric]);
        let merged = low.merge(high).merge(SelectionStats::default());
        assert_eq!((merged.min, merged.max), (Some(-1.0), Some(5.0)));
        assert_eq!((merged.count, merged.numbers), (4, 3));
    }

    #[test]
    fn rows_a_filter_hides_are_left_out_of_the_totals() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=10).map(|n| vec![n.to_string()]).collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let all = Range::parse_a1("A1:A10").unwrap();
        let hidden = [
            (RowIdx::clamped(1), RowIdx::clamped(3)),
            (RowIdx::clamped(9), RowIdx::clamped(9)),
        ];
        let stats = compute_small(&workbook, SheetId(0), &[all], &hidden).unwrap();
        assert_eq!((stats.count, stats.sum), (6, 36.0));
        assert_eq!(computed(&workbook.into(), &[all], &hidden), Some(stats));
    }

    #[test]
    fn a_missing_sheet_has_no_stats() {
        let workbook = Workbook::new_empty().unwrap();
        let areas = [Range::parse_a1("A1:A10").unwrap()];
        assert_eq!(compute_small(&workbook, SheetId(9), &areas, &[]), None);
        let running = AtomicBool::new(false);
        assert_eq!(
            compute(&RwLock::new(workbook), SheetId(9), &areas, &[], &running),
            None
        );
    }

    fn column_of_numbers(rows: u32) -> Workbook {
        let mut workbook = Workbook::new_empty().unwrap();
        let cells: Vec<Vec<String>> = (1..=rows)
            .map(|n| vec![n.to_string(), "x".into(), (n * 2).to_string()])
            .collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &cells)
            .unwrap();
        workbook
    }

    #[test]
    fn several_areas_are_summed_together() {
        let workbook = RwLock::new(column_of_numbers(10));
        let areas = [
            Range::parse_a1("A1:A10").unwrap(),
            Range::parse_a1("C1:C10").unwrap(),
        ];
        let stats = computed(&workbook, &areas, &[]).unwrap();
        assert_eq!((stats.count, stats.numbers, stats.sum), (20, 20, 165.0));
    }

    #[test]
    fn a_cell_in_two_areas_counts_once_per_area() {
        let workbook = RwLock::new(column_of_numbers(10));
        let areas = [
            Range::parse_a1("A1:A10").unwrap(),
            Range::parse_a1("A1:XFD1").unwrap(),
        ];
        let stats = computed(&workbook, &areas, &[]).unwrap();
        assert_eq!(stats.count, 10 + 3);
        assert_eq!(stats.sum, 55.0 + 1.0 + 2.0);
    }

    #[test]
    fn whole_columns_are_summed_where_the_sheet_has_data() {
        let workbook = RwLock::new(column_of_numbers(10));
        let areas = [
            Range::parse_a1("A1:A1048576").unwrap(),
            Range::parse_a1("C1:C1048576").unwrap(),
        ];
        let stats = computed(&workbook, &areas, &[]).unwrap();
        assert_eq!((stats.count, stats.sum), (20, 165.0));
    }

    #[test]
    fn many_small_areas_add_up_across_threads() {
        let workbook = RwLock::new(column_of_numbers(60));
        let areas: Vec<Range> = (1..=60)
            .map(|row| Range::parse_a1(&format!("A{row}:C{row}")).unwrap())
            .collect();
        assert!(cells_in(&areas) < PARALLEL_CELLS);
        let doubled: Vec<Range> = areas.iter().cycle().take(3_000).copied().collect();
        assert!(cells_in(&doubled) >= PARALLEL_CELLS);
        let once = computed(&workbook, &areas, &[]).unwrap();
        let many = computed(&workbook, &doubled, &[]).unwrap();
        assert_eq!(many.count, once.count * 50);
        assert_eq!(many.sum, once.sum * 50.0);
    }

    #[test]
    fn a_large_selection_adds_up_across_threads() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=30_000)
            .map(|n| vec![n.to_string(), "x".into()])
            .collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let all = Range::parse_a1("A1:B30000").unwrap();
        let stats = computed(&workbook.into(), &[all], &[]).unwrap();
        assert_eq!(stats.count, 60_000);
        assert_eq!(stats.numbers, 30_000);
        assert_eq!(stats.sum, 450_015_000.0);
    }
}

#[cfg(test)]
mod property;
