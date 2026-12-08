use std::num::NonZero;
use std::thread;

use crate::document::contents_of;
use zenkai_agent::status_summary::SummaryItem;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Contents, Range, RowIdx, SheetId};

const MAX_SCANNED: u64 = 500_000;
// Below this many cells the threads cost more than the scan.
const PARALLEL_CELLS: u64 = 5_000;
// Selections up to this size are summed on the UI thread; larger ones go to the background.
pub const INLINE_CELLS: u64 = 50_000;

// At most one background job runs; requests that arrive meanwhile collapse into one rerun
// on the latest selection.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum StatsJob {
    #[default]
    Idle,
    Running,
    Queued,
}

impl StatsJob {
    pub fn request(&mut self) -> bool {
        match self {
            Self::Idle => {
                *self = Self::Running;
                true
            }
            Self::Running | Self::Queued => {
                *self = Self::Queued;
                false
            }
        }
    }

    pub fn finish(&mut self) -> bool {
        let rerun = *self == Self::Queued;
        *self = if rerun { Self::Running } else { Self::Idle };
        rerun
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

// What the selection holds in all, before it is clipped to the used area.
pub fn cells_in(areas: &[Range]) -> u64 {
    areas.iter().map(Range::cell_count).sum()
}

// `skipped` are the runs of rows an AutoFilter hides, which the totals leave out as in Excel.
// A cell inside two areas counts twice, as in Excel.
pub fn compute(
    workbook: &Workbook,
    sheet: SheetId,
    areas: &[Range],
    skipped: &[(RowIdx, RowIdx)],
) -> Option<SelectionStats> {
    let end = workbook.used_end(sheet);
    let clipped: Vec<Range> = areas.iter().filter_map(|area| area.clip_to(end)).collect();
    let scanned = cells_in(&clipped);
    if scanned > MAX_SCANNED {
        return None;
    }
    let contents = contents_of(workbook, sheet)?;
    let workers = if scanned < PARALLEL_CELLS {
        1
    } else {
        thread::available_parallelism().map_or(1, NonZero::get) as u32
    };
    if workers == 1 {
        let tallies = clipped.iter().map(|area| tally(*area, &contents, skipped));
        return Some(tallies.fold(SelectionStats::default(), SelectionStats::merge));
    }
    let bands: Vec<Range> = clipped
        .iter()
        .flat_map(|area| bands_of(*area, workers))
        .collect();
    let per_thread = bands.len().div_ceil(workers as usize).max(1);
    let totals = thread::scope(|scope| {
        let handles: Vec<_> = bands
            .chunks(per_thread)
            .map(|group| {
                scope.spawn(|| {
                    group
                        .iter()
                        .map(|band| tally(*band, &contents, skipped))
                        .fold(SelectionStats::default(), SelectionStats::merge)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .fold(SelectionStats::default(), SelectionStats::merge)
    });
    Some(totals)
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

fn tally(
    band: Range,
    contents: &(impl Fn(CellPos) -> Contents + Sync),
    skipped: &[(RowIdx, RowIdx)],
) -> SelectionStats {
    let mut stats = SelectionStats::default();
    // The runs are sorted, so a row is found hidden by a binary search.
    let hidden = |row: RowIdx| {
        let at = skipped.partition_point(|(_, last)| *last < row);
        skipped.get(at).is_some_and(|(first, _)| *first <= row)
    };
    let rows = band.start.row.get()..=band.end.row.get();
    let visible = rows
        .map(|row| RowIdx::clamped(i64::from(row)))
        .filter(|row| !hidden(*row));
    for pos in visible.flat_map(|row| {
        (band.start.col.get()..=band.end.col.get())
            .map(move |col| CellPos::new(row, ColIdx::clamped(i64::from(col))))
    }) {
        match contents(pos) {
            Contents::Empty => {}
            Contents::Number(n) => {
                stats.count += 1;
                stats.numbers += 1;
                stats.sum += n;
                stats.min = extreme(stats.min, Some(n), f64::min);
                stats.max = extreme(stats.max, Some(n), f64::max);
            }
            Contents::NonNumeric => stats.count += 1,
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenkai_types::SheetId;

    #[test]
    fn requests_during_a_job_collapse_into_one_rerun() {
        let mut job = StatsJob::default();
        assert!(job.request());
        assert!(!job.request());
        assert!(!job.request());
        assert!(job.finish());
        assert!(!job.finish());
        assert_eq!(job, StatsJob::Idle);
        assert!(job.request());
    }

    #[test]
    fn a_small_selection_is_summed_without_threads() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=10).map(|n| vec![n.to_string()]).collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let stats = compute(
            &workbook,
            SheetId(0),
            &[Range::parse_a1("A1:A10").unwrap()],
            &[],
        )
        .unwrap();
        assert_eq!((stats.count, stats.sum), (10, 55.0));
    }

    fn tallied(cells: &[Contents]) -> SelectionStats {
        let band = Range::parse_a1(&format!("A1:A{}", cells.len())).unwrap();
        tally(band, &|pos: CellPos| cells[pos.row.get() as usize], &[])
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
        let stats = compute(&workbook, SheetId(0), &[all], &hidden).unwrap();
        assert_eq!((stats.count, stats.sum), (6, 36.0));
    }

    #[test]
    fn a_missing_sheet_has_no_stats() {
        let workbook = Workbook::new_empty().unwrap();
        assert_eq!(
            compute(
                &workbook,
                SheetId(9),
                &[Range::parse_a1("A1:A10").unwrap()],
                &[]
            ),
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
        let workbook = column_of_numbers(10);
        let areas = [
            Range::parse_a1("A1:A10").unwrap(),
            Range::parse_a1("C1:C10").unwrap(),
        ];
        let stats = compute(&workbook, SheetId(0), &areas, &[]).unwrap();
        assert_eq!((stats.count, stats.numbers, stats.sum), (20, 20, 165.0));
    }

    #[test]
    fn a_cell_in_two_areas_counts_once_per_area() {
        let workbook = column_of_numbers(10);
        let areas = [
            Range::parse_a1("A1:A10").unwrap(),
            Range::parse_a1("A1:XFD1").unwrap(),
        ];
        let stats = compute(&workbook, SheetId(0), &areas, &[]).unwrap();
        assert_eq!(stats.count, 10 + 3);
        assert_eq!(stats.sum, 55.0 + 1.0 + 2.0);
    }

    #[test]
    fn whole_columns_are_summed_where_the_sheet_has_data() {
        let workbook = column_of_numbers(10);
        let areas = [
            Range::parse_a1("A1:A1048576").unwrap(),
            Range::parse_a1("C1:C1048576").unwrap(),
        ];
        let stats = compute(&workbook, SheetId(0), &areas, &[]).unwrap();
        assert_eq!((stats.count, stats.sum), (20, 165.0));
    }

    #[test]
    fn areas_that_add_up_past_the_scan_limit_have_no_stats() {
        let mut workbook = Workbook::new_empty().unwrap();
        for (cell, text) in [("A1", "1"), ("C200000", "7"), ("C400000", "5")] {
            let cell = CellPos::parse_a1(cell).unwrap();
            workbook.set_input(SheetId(0), cell, text).unwrap();
        }
        let areas = [
            Range::parse_a1("A1:A300000").unwrap(),
            Range::parse_a1("C1:C300000").unwrap(),
        ];
        assert_eq!(compute(&workbook, SheetId(0), &areas, &[]), None);
        let fits = [
            Range::parse_a1("A1:A200000").unwrap(),
            Range::parse_a1("C1:C200000").unwrap(),
        ];
        let stats = compute(&workbook, SheetId(0), &fits, &[]).unwrap();
        assert_eq!((stats.count, stats.sum), (2, 8.0));
    }

    #[test]
    fn many_small_areas_add_up_across_threads() {
        let workbook = column_of_numbers(60);
        let areas: Vec<Range> = (1..=60)
            .map(|row| Range::parse_a1(&format!("A{row}:C{row}")).unwrap())
            .collect();
        assert!(cells_in(&areas) < PARALLEL_CELLS);
        let doubled: Vec<Range> = areas.iter().cycle().take(3_000).copied().collect();
        assert!(cells_in(&doubled) >= PARALLEL_CELLS);
        let once = compute(&workbook, SheetId(0), &areas, &[]).unwrap();
        let many = compute(&workbook, SheetId(0), &doubled, &[]).unwrap();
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
        let stats = compute(&workbook, SheetId(0), &[all], &[]).unwrap();
        assert_eq!(stats.count, 60_000);
        assert_eq!(stats.numbers, 30_000);
        assert_eq!(stats.sum, 450_015_000.0);
    }
}
