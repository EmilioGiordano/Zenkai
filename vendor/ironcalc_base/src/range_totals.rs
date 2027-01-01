use std::collections::{HashMap, VecDeque};

use crate::{
    calc_result::CalcResult, constants::LAST_COLUMN, expressions::types::CellReferenceIndex,
    final_lines::FinalLines, functions::util::ValueKind, lookup_indexes::Vector, model::Model,
};

// Shorter ranges are read each time: reading this many cells costs about 0.2 ms, and a column
// of formulas over short windows would push the long ranges out.
const MIN_CELLS: i64 = 1024;
// How many ranges are kept, the oldest giving way. An entry is 160 bytes, held twice because
// a hash map this full has as many free slots, plus its 32 bytes in `oldest`: 1.5 MB in all.
const MAX_KEPT: usize = 4096;

/// What the aggregates of a range need from its cells, read row by row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Totals {
    /// The numbers added one after the other to the sum the reading started from.
    pub(crate) sum: f64,
    pub(crate) numbers: f64,
    /// NaN when there are no numbers, as `max`.
    pub(crate) min: f64,
    pub(crate) max: f64,
    /// How many cells are not empty.
    pub(crate) filled: f64,
}

impl Totals {
    fn starting_at(sum: f64) -> Totals {
        Totals {
            sum,
            numbers: 0.0,
            min: f64::NAN,
            max: f64::NAN,
            filled: 0.0,
        }
    }

    fn add(&mut self, value: f64) {
        self.sum += value;
        self.numbers += 1.0;
        self.min = value.min(self.min);
        self.max = value.max(self.max);
        self.filled += 1.0;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Reading {
    // The sum starts at the number with these bits, since adding it last could round otherwise.
    UpToAnError { start: u64 },
    PastErrors,
}

// The ranges that start at the same cell and have the same columns: reading a longer one
// continues where a shorter one ended.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Anchor {
    sheet: u32,
    row: i32,
    column: i32,
    last_column: i32,
    reading: Reading,
}

#[derive(Clone, Copy)]
struct Reached {
    row: i32,
    totals: Totals,
}

// Two rows are remembered so that a running sum and a whole range that start at the same cell
// do not undo each other.
#[derive(Clone, Copy, Default)]
struct Kept {
    reached: [Option<Reached>; 2],
    first_error: Option<(i32, i32)>,
}

impl Kept {
    fn nearest(&self, row: i32) -> Option<Reached> {
        self.reached
            .iter()
            .flatten()
            .filter(|reached| reached.row <= row)
            .max_by_key(|reached| reached.row)
            .copied()
    }

    fn remember(&mut self, new: Reached) {
        // None sorts first, so a free place is taken before the shorter range.
        if let Some(shortest) = self
            .reached
            .iter_mut()
            .min_by_key(|reached| reached.map(|reached| reached.row))
        {
            *shortest = Some(new);
        }
    }
}

/// Totals of the long ranges that aggregates read, so formulas over the same range share one
/// reading and a running sum continues from the row above.
///
/// They live only while an evaluation, or that of the conditional formatting rules, runs. A
/// total is kept only when every cell it read holds its final value; nothing changes such a
/// cell then, except a spill, which calls `forget`.
pub(crate) struct RangeTotals {
    active: bool,
    enabled: bool,
    kept: HashMap<Anchor, Kept>,
    oldest: VecDeque<Anchor>,
    last_rows: HashMap<u32, i32>,
    final_lines: FinalLines,
    lists_pending: bool,
    // Tells a reading that a spill wrote cells while it ran.
    forgotten: u64,
    #[cfg(test)]
    row_walks: u32,
}

impl RangeTotals {
    pub(crate) fn new() -> RangeTotals {
        RangeTotals {
            active: false,
            enabled: true,
            kept: HashMap::new(),
            oldest: VecDeque::new(),
            last_rows: HashMap::new(),
            final_lines: FinalLines::default(),
            lists_pending: false,
            forgotten: 0,
            #[cfg(test)]
            row_walks: 0,
        }
    }

    pub(crate) fn start(&mut self) {
        self.forget();
        self.active = self.enabled;
        self.lists_pending = false;
    }

    /// As [`RangeTotals::start`] when `Model::cells` has every formula left to evaluate.
    pub(crate) fn start_incremental(&mut self) {
        self.start();
        self.lists_pending = self.active;
    }

    pub(crate) fn finish(&mut self) {
        self.forget();
        self.active = false;
        self.lists_pending = false;
    }

    // A spill writes or clears cells a total may have read.
    pub(crate) fn forget(&mut self) {
        self.kept = HashMap::new();
        self.oldest = VecDeque::new();
        self.last_rows = HashMap::new();
        self.final_lines = FinalLines::default();
        self.forgotten += 1;
    }

    #[cfg(test)]
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn lists_pending(&self) -> bool {
        self.lists_pending
    }

    /// Changes each time a spill writes cells.
    pub(crate) fn times_forgotten(&self) -> u64 {
        self.forgotten
    }

    pub(crate) fn final_lines(&self) -> &FinalLines {
        &self.final_lines
    }

    #[cfg(test)]
    pub(crate) fn note_walk(&mut self) {
        self.final_lines.note_walk();
    }

    /// Notes that no cell of `vector` changes while this evaluation runs, unless a spill does it.
    pub(crate) fn keep_final(&mut self, vector: Vector) {
        if self.active {
            self.final_lines.keep(vector);
        }
    }

    pub(crate) fn keep_last_of_kind(&mut self, vector: Vector, kind: ValueKind, last: Option<i32>) {
        if self.active {
            self.final_lines.keep_last_of_kind(vector, kind, last);
        }
    }

    fn entry(&mut self, anchor: Anchor) -> &mut Kept {
        if !self.kept.contains_key(&anchor) {
            if self.kept.len() >= MAX_KEPT {
                if let Some(oldest) = self.oldest.pop_front() {
                    self.kept.remove(&oldest);
                }
            }
            self.oldest.push_back(anchor);
        }
        self.kept.entry(anchor).or_default()
    }
}

impl Model<'_> {
    /// The highest row of the sheet with a cell, 1 in an empty sheet, as `dimension` gives it
    /// without reading the columns.
    pub(crate) fn last_used_row(&mut self, sheet: u32) -> Result<i32, String> {
        if let Some(row) = self.range_totals.last_rows.get(&sheet) {
            return Ok(*row);
        }
        #[cfg(test)]
        {
            self.range_totals.row_walks += 1;
        }
        let row = self
            .workbook
            .worksheet(sheet)?
            .sheet_data
            .last_row()
            .unwrap_or(1);
        if self.range_totals.active {
            self.range_totals.last_rows.insert(sheet, row);
        }
        Ok(row)
    }

    /// The totals of a range whose numbers are added to `start`, or its first error. None when
    /// the caller must read the cells itself.
    pub(crate) fn totals_up_to_error(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
        start: f64,
    ) -> Option<Result<Totals, CalcResult>> {
        let reading = Reading::UpToAnError {
            start: start.to_bits(),
        };
        self.range_totals_of(left, right, reading)
    }

    /// The totals of a range, errors skipped. None when the caller must read the cells itself.
    pub(crate) fn totals_past_errors(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    ) -> Option<Totals> {
        self.range_totals_of(left, right, Reading::PastErrors)?.ok()
    }

    fn range_totals_of(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
        reading: Reading,
    ) -> Option<Result<Totals, CalcResult>> {
        if !self.range_totals.active {
            return None;
        }
        // Whole, though a kept total or the end of the sheet leaves cells unread: a spill that
        // reaches any of them later must be evaluated before the formula that reads the total.
        self.spill_reads.record(left, right);
        let height = i64::from(right.row) - i64::from(left.row) + 1;
        let width = i64::from(right.column) - i64::from(left.column) + 1;
        // SUM stops at the last column used when the range is made of whole rows.
        let whole_rows = left.column == 1 && right.column == LAST_COLUMN;
        if height < 1 || width < 1 || height * width < MIN_CELLS || whole_rows {
            return None;
        }
        // Every cell below the last used row is empty and adds nothing. Finding that row reads
        // every row of the sheet, so only a range that has more rows than that looks for it.
        let worksheet = self.workbook.worksheet(left.sheet).ok()?;
        let last_row = if height > worksheet.sheet_data.row_count() as i64 {
            right.row.min(self.last_used_row(left.sheet).ok()?)
        } else {
            right.row
        };
        let anchor = Anchor {
            sheet: left.sheet,
            row: left.row,
            column: left.column,
            last_column: right.column,
            reading,
        };
        let kept = self
            .range_totals
            .kept
            .get(&anchor)
            .copied()
            .unwrap_or_default();
        if let Some((row, column)) = kept.first_error.filter(|(row, _)| *row <= last_row) {
            let error = self.evaluate_cell(CellReferenceIndex {
                sheet: left.sheet,
                row,
                column,
            });
            return error.is_error().then_some(Err(error));
        }
        let start = match reading {
            Reading::UpToAnError { start } => f64::from_bits(start),
            Reading::PastErrors => 0.0,
        };
        let (mut totals, first_row) = match kept.nearest(last_row) {
            Some(reached) => (reached.totals, reached.row + 1),
            None => (Totals::starting_at(start), left.row),
        };
        if first_row > last_row {
            return Some(Ok(totals));
        }

        let forgotten = self.range_totals.forgotten;
        let circular_hits = self.circular_hits;
        // The first reader of a formula can see an infinite number or a NaN that the cell
        // then stores as an error.
        let mut finite = true;
        let mut first_error = None;
        'cells: for row in first_row..=last_row {
            for column in left.column..=right.column {
                let value = self.evaluate_cell(CellReferenceIndex {
                    sheet: left.sheet,
                    row,
                    column,
                });
                match value {
                    CalcResult::Number(value) => {
                        finite &= value.is_finite();
                        totals.add(value);
                    }
                    CalcResult::EmptyCell | CalcResult::EmptyArg => {}
                    error @ CalcResult::Error { .. } if reading != Reading::PastErrors => {
                        first_error = Some(((row, column), error));
                        break 'cells;
                    }
                    _ => totals.filled += 1.0,
                }
            }
        }
        if finite && self.range_totals.forgotten == forgotten && self.circular_hits == circular_hits
        {
            let entry = self.range_totals.entry(anchor);
            match &first_error {
                Some((at, _)) => entry.first_error = Some(*at),
                None => entry.remember(Reached {
                    row: last_row,
                    totals,
                }),
            }
        }
        match first_error {
            Some((_, error)) => Some(Err(error)),
            None => Some(Ok(totals)),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::mem::size_of;

    use super::{Anchor, Kept, Totals, MAX_KEPT, MIN_CELLS};
    use crate::expressions::token::Error;
    use crate::expressions::types::CellReferenceIndex;
    use crate::test::util::new_empty_model;
    use crate::types::Cell;
    use crate::{calc_result::CalcResult, Model};

    const ROWS: i32 = 1500;

    fn at(row: i32, column: i32) -> CellReferenceIndex {
        CellReferenceIndex {
            sheet: 0,
            row,
            column,
        }
    }

    // Column A holds 1 in every row; the totals are active.
    fn ones() -> Model<'static> {
        let mut model = new_empty_model();
        for row in 1..=ROWS {
            put(&mut model, row, 1.0);
        }
        model.range_totals.start();
        model
    }

    // Behind the back of the totals, to tell what they read again.
    fn put(model: &mut Model, row: i32, v: f64) {
        let sheet_data = &mut model.workbook.worksheets[0].sheet_data;
        sheet_data.insert(row, 1, Cell::NumberCell { v, s: 0 });
    }

    fn put_error(model: &mut Model, row: i32) {
        let error = Cell::ErrorCell {
            ei: Error::DIV,
            s: 0,
        };
        model.workbook.worksheets[0]
            .sheet_data
            .insert(row, 1, error);
    }

    fn sum_to(model: &mut Model, row: i32) -> Option<f64> {
        let totals = model.totals_up_to_error(at(1, 1), at(row, 1), 0.0)?;
        totals.ok().map(|totals| totals.sum)
    }

    #[test]
    fn a_range_is_kept_from_the_fewest_cells() {
        let fewest = MIN_CELLS as i32;
        let mut model = ones();
        assert_eq!(sum_to(&mut model, fewest - 1), None);
        assert_eq!(sum_to(&mut model, fewest), Some(f64::from(fewest)));
        put(&mut model, 1, 100.0);
        assert_eq!(sum_to(&mut model, fewest), Some(f64::from(fewest)));
        model.range_totals.finish();
        assert_eq!(sum_to(&mut model, fewest), None);
    }

    #[test]
    fn a_longer_range_reads_only_the_rows_added() {
        let mut model = ones();
        assert_eq!(sum_to(&mut model, 1100), Some(1100.0));
        put(&mut model, 1100, 50.0);
        put(&mut model, 1101, 7.0);
        assert_eq!(sum_to(&mut model, 1101), Some(1107.0));
        // A shorter one than any kept is read from the start.
        assert_eq!(sum_to(&mut model, 1099), Some(1099.0));
        put(&mut model, 1, 9.0);
        assert_eq!(sum_to(&mut model, 1098), Some(1106.0));
    }

    #[test]
    fn a_running_sum_and_a_whole_range_do_not_undo_each_other() {
        let mut model = ones();
        assert_eq!(sum_to(&mut model, 1100), Some(1100.0));
        assert_eq!(sum_to(&mut model, ROWS), Some(1500.0));
        put(&mut model, 1, 100.0);
        for row in 1101..1200 {
            assert_eq!(sum_to(&mut model, row), Some(f64::from(row)));
            assert_eq!(sum_to(&mut model, ROWS), Some(1500.0));
        }
    }

    #[test]
    fn a_range_past_the_used_rows_ends_at_the_last_one() {
        let mut model = ones();
        assert_eq!(sum_to(&mut model, 1_048_576), Some(1500.0));
        let below = model.totals_past_errors(at(ROWS + 1, 1), at(1_048_576, 1));
        assert_eq!(below.map(|totals| totals.filled), Some(0.0));
    }

    #[test]
    fn only_a_range_taller_than_the_sheet_walks_its_rows() {
        let mut model = ones();
        assert_eq!(sum_to(&mut model, 1100), Some(1100.0));
        assert_eq!(sum_to(&mut model, ROWS), Some(1500.0));
        assert_eq!(model.range_totals.row_walks, 0);
        assert_eq!(sum_to(&mut model, ROWS + 1), Some(1500.0));
        assert_eq!(sum_to(&mut model, 1_048_576), Some(1500.0));
        assert_eq!(model.range_totals.row_walks, 1);
    }

    #[test]
    fn spills_that_total_a_shorter_range_walk_no_rows() {
        let mut model = ones();
        model.range_totals.finish();
        for row in 1..=20 {
            model._set(&format!("C{row}"), "=SEQUENCE(1,2)*SUM($A$1:$A$1100)");
        }
        model.evaluate();
        assert_eq!(model._get_text("D20"), "2200");
        assert_eq!(model.range_totals.row_walks, 0);
    }

    #[test]
    fn the_first_error_answers_only_the_ranges_that_reach_it() {
        let mut model = ones();
        put_error(&mut model, 1200);
        for row in [1300, 1400, 1200] {
            let totals = model.totals_up_to_error(at(1, 1), at(row, 1), 0.0);
            let Some(Err(CalcResult::Error { error, origin, .. })) = totals else {
                panic!("no error up to row {row}");
            };
            assert_eq!((error, origin), (Error::DIV, at(1200, 1)));
        }
        assert_eq!(sum_to(&mut model, 1199), Some(1199.0));
        let past = model.totals_past_errors(at(1, 1), at(ROWS, 1)).unwrap();
        assert_eq!((past.numbers, past.filled), (1499.0, 1500.0));
    }

    #[test]
    fn a_range_with_an_infinite_number_is_read_again() {
        let mut model = ones();
        put(&mut model, 3, f64::INFINITY);
        assert_eq!(sum_to(&mut model, 1100), Some(f64::INFINITY));
        put(&mut model, 3, 1.0);
        assert_eq!(sum_to(&mut model, 1100), Some(1100.0));
    }

    // A1100 reads A9, which spills into A10:A12 after those rows were read as they were.
    #[test]
    fn a_range_a_spill_reaches_during_the_reading_is_read_again() {
        let mut model = ones();
        for row in 10..=12 {
            model._cell_clear_all(0, row, 1).unwrap();
        }
        model._set("A9", "=SEQUENCE(4)*100");
        model._set("A1100", "=A9");
        let mut sum = || {
            let totals = model.totals_up_to_error(at(10, 1), at(ROWS, 1), 0.0);
            totals.and_then(|totals| totals.ok().map(|totals| totals.sum))
        };
        // 1487 ones and the 100 of A1100, without the 200, 300 and 400 of the spill at first.
        assert_eq!(sum(), Some(1587.0));
        assert_eq!(sum(), Some(2487.0));
    }

    // A1100 counts the range it is in, so the count that is running reads it as an error, and
    // the next one reads the number it ends up with.
    #[test]
    fn a_range_that_met_a_cycle_during_the_reading_is_read_again() {
        let mut model = ones();
        model._set("A1100", "=C1200");
        model._set("C1200", "=COUNT(A1:A1500)");
        model._set("C1201", "=COUNT(A1:A1500)");
        model.evaluate();
        assert!(model.circular_hits > 0);
        assert_eq!(model._get_text("C1200"), "1499");
        assert_eq!(model._get_text("C1201"), "1500");
    }

    #[test]
    fn a_sum_that_starts_elsewhere_is_another_reading() {
        let mut model = ones();
        assert_eq!(sum_to(&mut model, ROWS), Some(1500.0));
        let totals = model.totals_up_to_error(at(1, 1), at(ROWS, 1), 5.0);
        assert!(matches!(totals, Some(Ok(Totals { sum, .. })) if sum == 1505.0));
    }

    #[test]
    fn forgetting_reads_the_cells_and_the_last_row_again() {
        let mut model = ones();
        assert_eq!(sum_to(&mut model, 1_048_576), Some(1500.0));
        put(&mut model, ROWS + 1, 1.0);
        model.range_totals.forget();
        assert_eq!(sum_to(&mut model, 1_048_576), Some(1501.0));
    }

    #[test]
    fn a_kept_total_is_recorded_as_read_by_each_formula() {
        let mut model = ones();
        model.spill_reads.start();
        model.spill_reads.set_reader(1);
        assert_eq!(sum_to(&mut model, 1100), Some(1100.0));
        model.spill_reads.set_reader(2);
        assert_eq!(sum_to(&mut model, 2000), Some(1500.0));
        assert_eq!(sum_to(&mut model, 2000), Some(1500.0));
        assert_eq!(model.spill_reads.first_reader(at(1100, 1), (1, 1)), Some(1));
        assert_eq!(model.spill_reads.first_reader(at(1101, 1), (1, 1)), Some(2));
        assert_eq!(model.spill_reads.first_reader(at(1900, 1), (1, 1)), Some(2));
        assert_eq!(model.spill_reads.first_reader(at(2001, 1), (1, 1)), None);
    }

    #[test]
    fn the_oldest_range_gives_way_past_the_most_kept() {
        let mut model = ones();
        let last = at(ROWS, 1);
        let mut sum = |start: usize| {
            let totals = model.totals_up_to_error(at(400, 1), last, start as f64);
            totals.map(|totals| totals.is_ok())
        };
        for start in 0..MAX_KEPT {
            assert_eq!(sum(start), Some(true));
        }
        assert_eq!(model.range_totals.kept.len(), MAX_KEPT);
        let first = *model.range_totals.oldest.front().unwrap();
        let next = model.totals_up_to_error(at(400, 1), last, MAX_KEPT as f64);
        assert!(matches!(next, Some(Ok(_))));
        assert_eq!(model.range_totals.kept.len(), MAX_KEPT);
        assert_eq!(model.range_totals.oldest.len(), MAX_KEPT);
        assert!(!model.range_totals.kept.contains_key(&first));
    }

    #[test]
    fn the_most_kept_fit_their_memory() {
        let slots = (MAX_KEPT * 8 / 7).next_power_of_two();
        let bytes = slots * (size_of::<(Anchor, Kept)>() + 1) + MAX_KEPT * size_of::<Anchor>();
        assert!(bytes <= 1_500_000, "{bytes} bytes");
    }
}
