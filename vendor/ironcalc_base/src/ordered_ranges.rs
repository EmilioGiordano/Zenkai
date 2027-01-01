use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::Arc;

use crate::{
    array_room::reference_size,
    calc_result::CalcResult,
    cell_areas::CellArea,
    expressions::types::CellReferenceIndex,
    model::Model,
    range_cells::RangeCells,
    spill_writes::{SpillWrite, MAX_COMPARED},
};

// Fewer cells are read in about 10 µs, near what the rest of a formula costs.
const MIN_CELLS: usize = 64;
// Bounds what one evaluation keeps: 8 million numbers, as eight whole columns of a million or
// eighty ranges of 100,000. Past it a range is read for each formula.
const KEPT_BYTES: usize = 64 << 20;
const NUMBER_BYTES: usize = size_of::<f64>();
// What a range costs besides its numbers: a place in both tables, which hold as many free ones
// when they have just grown, and the head of its list.
const AREA_BYTES: usize =
    2 * (2 * size_of::<CellArea>() + size_of::<Kept>() + 2) + size_of::<Vec<f64>>() + 16;

#[derive(Clone)]
enum Kept {
    // In ascending order.
    Numbers(Arc<Vec<f64>>),
    // The (row, column) of the first cell with an error, which is what a function gives.
    Error((i32, i32)),
}

impl Kept {
    fn bytes(&self) -> usize {
        match self {
            Kept::Numbers(numbers) => numbers.len() * NUMBER_BYTES,
            Kept::Error(_) => 0,
        }
    }
}

/// The numbers of the ranges that functions such as RANK, MEDIAN and LARGE read, in order, so
/// that formulas over the same range read and order it once.
///
/// They live only while an evaluation, or that of the conditional formatting rules, runs. The
/// first formula over a range only notes it, so that one alone costs what it did; the second
/// keeps its numbers, if every cell holds its final value. Nothing changes such a cell then,
/// except a spill, which calls `forget_reached`.
pub(crate) struct OrderedRanges {
    active: bool,
    enabled: bool,
    noted: HashSet<CellArea>,
    kept: HashMap<CellArea, Kept>,
    budget: usize,
    bytes_left: usize,
    // Tells a reading that a spill wrote cells while it ran.
    spills: u64,
    #[cfg(test)]
    pub(crate) built: u32,
}

impl OrderedRanges {
    pub(crate) fn new() -> OrderedRanges {
        OrderedRanges::with_budget(KEPT_BYTES)
    }

    // A separate constructor so tests can exhaust a small budget.
    fn with_budget(budget: usize) -> OrderedRanges {
        OrderedRanges {
            active: false,
            enabled: true,
            noted: HashSet::new(),
            kept: HashMap::new(),
            budget,
            bytes_left: budget,
            spills: 0,
            #[cfg(test)]
            built: 0,
        }
    }

    pub(crate) fn start(&mut self) {
        self.forget();
        self.active = self.enabled;
    }

    pub(crate) fn finish(&mut self) {
        self.forget();
        self.active = false;
    }

    fn forget(&mut self) {
        self.noted = HashSet::new();
        self.kept = HashMap::new();
        self.bytes_left = self.budget;
    }

    pub(crate) fn forget_reached(&mut self, spill: &SpillWrite) {
        self.spills += 1;
        if self.kept.len() > MAX_COMPARED {
            self.forget();
            return;
        }
        let mut refund = 0;
        self.kept.retain(|area, kept| {
            let is_reached = spill.reaches(area);
            if is_reached {
                refund += kept.bytes();
            }
            !is_reached
        });
        self.bytes_left += refund;
    }

    #[cfg(test)]
    pub(crate) fn holds(&self, area: &CellArea) -> bool {
        self.kept.contains_key(area)
    }

    #[cfg(test)]
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    // Whether another formula read the area before. If not, notes that one does now.
    fn was_read(&mut self, area: CellArea) -> bool {
        if self.noted.contains(&area) {
            return true;
        }
        if self.bytes_left >= AREA_BYTES {
            self.bytes_left -= AREA_BYTES;
            self.noted.insert(area);
        }
        false
    }

    fn keep(&mut self, area: CellArea, kept: Kept) {
        self.bytes_left -= kept.bytes();
        self.kept.insert(area, kept);
    }
}

/// The numbers a function was given, without what it skips.
pub(crate) enum RangeNumbers {
    AsRead(Vec<f64>),
    /// Shared with the other formulas over the range, in ascending order and all finite.
    Ordered(Arc<Vec<f64>>),
}

#[derive(Clone, Copy)]
pub(crate) enum Extreme {
    Largest,
    Smallest,
}

/// Numbers in order, counted from one of the extremes.
pub(crate) enum Counted {
    FromFirst(Arc<Vec<f64>>),
    FromLast(Arc<Vec<f64>>),
}

impl Counted {
    /// The number at `position`, from 0.
    pub(crate) fn at(&self, position: usize) -> Option<f64> {
        match self {
            Counted::FromFirst(numbers) => numbers.get(position).copied(),
            Counted::FromLast(numbers) => from_largest(numbers, position),
        }
    }
}

// Equal numbers, as 0 and -0, stay in the order they were read when a stable sort uses it.
fn ascending(a: &f64, b: &f64) -> Ordering {
    a.partial_cmp(b).unwrap_or(Ordering::Equal)
}

impl RangeNumbers {
    pub(crate) fn len(&self) -> usize {
        match self {
            RangeNumbers::AsRead(numbers) => numbers.len(),
            RangeNumbers::Ordered(numbers) => numbers.len(),
        }
    }

    pub(crate) fn in_ascending_order(self) -> Arc<Vec<f64>> {
        match self {
            RangeNumbers::AsRead(mut numbers) => {
                numbers.sort_by(ascending);
                Arc::new(numbers)
            }
            RangeNumbers::Ordered(numbers) => numbers,
        }
    }

    pub(crate) fn counted_from(self, extreme: Extreme) -> Counted {
        match (self, extreme) {
            (numbers, Extreme::Smallest) => Counted::FromFirst(numbers.in_ascending_order()),
            (RangeNumbers::AsRead(mut numbers), Extreme::Largest) => {
                numbers.sort_by(|a, b| ascending(b, a));
                Counted::FromFirst(Arc::new(numbers))
            }
            (RangeNumbers::Ordered(numbers), Extreme::Largest) => Counted::FromLast(numbers),
        }
    }

    /// How many are below `number`, equal to it and above it.
    pub(crate) fn around(&self, number: f64) -> (usize, usize, usize) {
        match self {
            RangeNumbers::AsRead(numbers) => {
                let (mut below, mut equal, mut above) = (0, 0, 0);
                for other in numbers {
                    below += usize::from(*other < number);
                    equal += usize::from(*other == number);
                    above += usize::from(*other > number);
                }
                (below, equal, above)
            }
            RangeNumbers::Ordered(numbers) => {
                let below = numbers.partition_point(|other| *other < number);
                let up_to = numbers.partition_point(|other| *other <= number);
                (below, up_to - below, numbers.len() - up_to)
            }
        }
    }
}

// The number at `position`, from 0, of a stable sort in descending order of the numbers that
// `numbers` holds in ascending order, all finite.
fn from_largest(numbers: &[f64], position: usize) -> Option<f64> {
    let index = numbers.len().checked_sub(position.checked_add(1)?)?;
    let number = numbers[index];
    if number != 0.0 {
        return Some(number);
    }
    // 0 and -0 are equal, and a stable sort leaves them in the order of the cells both ways.
    let first = numbers.partition_point(|other| *other < 0.0);
    let end = numbers.partition_point(|other| *other <= 0.0);
    numbers
        .get(first + position - (numbers.len() - end))
        .copied()
}

impl Model<'_> {
    /// The numbers of the reference, or its first error, for a function that does not need to
    /// know where they were. A formula holds them, shared or not, so they count for its limit.
    pub(crate) fn range_numbers(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
        cell: CellReferenceIndex,
    ) -> Result<RangeNumbers, CalcResult> {
        match self.numbers_read_before(left, right, cell) {
            Some(numbers) => {
                let numbers = numbers?;
                self.room_for::<f64>(1, numbers.len(), cell)?;
                Ok(numbers)
            }
            None => self
                .numbers_from_range(left, right, cell)
                .map(RangeNumbers::AsRead),
        }
    }

    /// The numbers of a range that another formula read in this evaluation, or its first error.
    /// `None` when the caller must read it by itself.
    pub(crate) fn numbers_read_before(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
        cell: CellReferenceIndex,
    ) -> Option<Result<RangeNumbers, CalcResult>> {
        // A name that is evaluated again counts each cell it reads.
        if !self.ordered_ranges.active || left.sheet != right.sheet || self.is_repeating_a_name() {
            return None;
        }
        let (rows, columns) = reference_size(left, right);
        if rows.saturating_mul(columns) < MIN_CELLS {
            return None;
        }
        let area = CellArea {
            sheet: left.sheet,
            first: (left.row, left.column),
            last: (right.row, right.column),
        };
        match self.ordered_ranges.kept.get(&area).cloned() {
            Some(Kept::Numbers(numbers)) => return Some(Ok(RangeNumbers::Ordered(numbers))),
            Some(Kept::Error((row, column))) => {
                let error = self.evaluate_cell(CellReferenceIndex {
                    sheet: left.sheet,
                    row,
                    column,
                });
                return error.is_error().then_some(Err(error));
            }
            None => {}
        }
        if !self.ordered_ranges.was_read(area) {
            return None;
        }
        let cells = RangeCells::new(self, left, right, cell).ok()?;
        let spills = self.ordered_ranges.spills;
        let circular_hits = self.circular_hits;
        let mut numbers = Vec::new();
        let error = self.visit_numbers_until_error(cells, |_, number| numbers.push(number));
        // The first reader of a formula can see an infinite number or a NaN that the cell then
        // stores as an error.
        let is_final = self.ordered_ranges.spills == spills
            && self.circular_hits == circular_hits
            && numbers.iter().all(|number| number.is_finite());
        if let Some((at, error)) = error {
            if is_final {
                let first = Kept::Error((at.row, at.column));
                self.ordered_ranges.keep(area, first);
            }
            return Some(Err(error));
        }
        if !is_final || numbers.len() * NUMBER_BYTES > self.ordered_ranges.bytes_left {
            return Some(Ok(RangeNumbers::AsRead(numbers)));
        }
        numbers.sort_by(ascending);
        numbers.shrink_to_fit();
        #[cfg(test)]
        {
            self.ordered_ranges.built += 1;
        }
        let numbers = Arc::new(numbers);
        let kept = Kept::Numbers(Arc::clone(&numbers));
        self.ordered_ranges.keep(area, kept);
        Some(Ok(RangeNumbers::Ordered(numbers)))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::expressions::token::Error;
    use crate::test::util::new_empty_model;
    use crate::types::Cell;

    const ROWS: i32 = 100;

    fn at(row: i32, column: i32) -> CellReferenceIndex {
        CellReferenceIndex {
            sheet: 0,
            row,
            column,
        }
    }

    // Behind the back of what is kept, to tell what is read again.
    fn put(model: &mut Model, row: i32, v: f64) {
        let sheet_data = &mut model.workbook.worksheets[0].sheet_data;
        sheet_data.insert(row, 1, Cell::NumberCell { v, s: 0 });
    }

    // Column A holds the numbers of its rows, and ranges are kept within `budget` bytes.
    fn numbered(budget: usize) -> Model<'static> {
        let mut model = new_empty_model();
        for row in 1..=ROWS {
            put(&mut model, row, f64::from(row));
        }
        model.ordered_ranges = OrderedRanges::with_budget(budget);
        model.ordered_ranges.start();
        model
    }

    // The largest number down to `row`, and whether the range is kept.
    fn largest_to(model: &mut Model, row: i32) -> (f64, bool) {
        let numbers = model.range_numbers(at(1, 1), at(row, 1), at(1, 9));
        let numbers = numbers.map_err(|_| ()).unwrap();
        let is_kept = matches!(numbers, RangeNumbers::Ordered(_));
        (*numbers.in_ascending_order().last().unwrap(), is_kept)
    }

    #[test]
    fn a_range_is_kept_from_the_fewest_cells_when_read_a_second_time() {
        let mut model = numbered(KEPT_BYTES);
        for _ in 0..3 {
            assert_eq!(largest_to(&mut model, 63), (63.0, false));
        }
        assert_eq!(largest_to(&mut model, 64), (64.0, false));
        assert_eq!(largest_to(&mut model, 64), (64.0, true));
        put(&mut model, 1, 500.0);
        assert_eq!(largest_to(&mut model, 64), (64.0, true));
        model.ordered_ranges.finish();
        for _ in 0..3 {
            assert_eq!(largest_to(&mut model, 64), (500.0, false));
        }
    }

    #[test]
    fn a_range_is_kept_only_within_the_budget() {
        let needed = AREA_BYTES + 100 * NUMBER_BYTES;
        for (budget, fits) in [(needed, true), (needed - 1, false)] {
            let mut model = numbered(budget);
            largest_to(&mut model, 100);
            assert_eq!(largest_to(&mut model, 100), (100.0, fits));
            // No room is left to note another one.
            for _ in 0..3 {
                assert!(!fits || !largest_to(&mut model, 99).1);
            }
        }
    }

    #[test]
    fn a_spill_drops_only_the_ranges_it_reaches_and_gives_their_bytes_back() {
        let mut model = numbered(KEPT_BYTES);
        largest_to(&mut model, 100);
        let noted = model.ordered_ranges.bytes_left;
        assert!(largest_to(&mut model, 100).1);
        let kept = model.ordered_ranges.bytes_left;
        let beside = SpillWrite::of(at(5, 2), (2, 2)).unwrap();
        model.ordered_ranges.forget_reached(&beside);
        assert_eq!(model.ordered_ranges.bytes_left, kept);
        put(&mut model, 3, 300.0);
        assert_eq!(largest_to(&mut model, 100), (100.0, true));
        let into = SpillWrite::of(at(100, 1), (1, 2)).unwrap();
        model.ordered_ranges.forget_reached(&into);
        // Only its anchor is in the range.
        assert_eq!(model.ordered_ranges.bytes_left, kept);
        let into = SpillWrite::of(at(99, 1), (1, 2)).unwrap();
        model.ordered_ranges.forget_reached(&into);
        assert_eq!(model.ordered_ranges.bytes_left, noted);
        assert_eq!(largest_to(&mut model, 100), (300.0, true));
    }

    #[test]
    fn a_spill_is_compared_with_a_bounded_number_of_ranges() {
        let elsewhere = SpillWrite::of(at(1, 20), (2, 2)).unwrap();
        for (count, left) in [(MAX_COMPARED, MAX_COMPARED), (MAX_COMPARED + 1, 0)] {
            let mut model = new_empty_model();
            model.ordered_ranges.start();
            for row in (1..).take(count) {
                for _ in 0..2 {
                    let numbers = model.range_numbers(at(row, 1), at(row + 63, 1), at(1, 9));
                    assert!(numbers.is_ok());
                }
            }
            assert_eq!(model.ordered_ranges.kept.len(), count);
            model.ordered_ranges.forget_reached(&elsewhere);
            assert_eq!(model.ordered_ranges.kept.len(), left);
        }
    }

    #[test]
    fn a_range_with_an_infinite_number_is_read_each_time() {
        let mut model = numbered(KEPT_BYTES);
        put(&mut model, 7, f64::INFINITY);
        for _ in 0..3 {
            assert_eq!(largest_to(&mut model, 100), (f64::INFINITY, false));
        }
        put(&mut model, 7, 7.0);
        assert_eq!(largest_to(&mut model, 100), (100.0, true));
    }

    // A100 reads A9, which spills into A10:A12 after those rows were read as they were.
    #[test]
    fn a_range_a_spill_reaches_during_the_reading_is_read_again() {
        let mut model = numbered(KEPT_BYTES);
        for row in 10..=12 {
            model._cell_clear_all(0, row, 1).unwrap();
        }
        model._set("A9", "=SEQUENCE(4)*100");
        model._set("A100", "=A9");
        let noted = CellArea {
            sheet: 0,
            first: (10, 1),
            last: (ROWS, 1),
        };
        assert!(!model.ordered_ranges.was_read(noted));
        let mut largest = || {
            let numbers = model.range_numbers(at(10, 1), at(ROWS, 1), at(1, 9));
            let numbers = numbers.map_err(|_| ()).unwrap();
            let is_kept = matches!(numbers, RangeNumbers::Ordered(_));
            (numbers.len(), is_kept)
        };
        assert_eq!(largest(), (88, false));
        assert_eq!(largest(), (91, true));
    }

    // C1 reads A50, which reads C1 while it is evaluated and takes the error of the circle for 5.
    #[test]
    fn a_range_read_through_a_circle_is_read_again() {
        let mut model = numbered(KEPT_BYTES);
        model._set("A50", "=IFERROR(C1,5)");
        model._set("C1", "=MEDIAN(A1:A100)");
        let noted = CellArea {
            sheet: 0,
            first: (1, 1),
            last: (ROWS, 1),
        };
        assert!(!model.ordered_ranges.was_read(noted));
        let hits = model.circular_hits;
        model.evaluate_cell(at(1, 3));
        assert!(model.circular_hits > hits);
        assert!(!model.ordered_ranges.holds(&noted));
        assert_eq!(largest_to(&mut model, 100), (100.0, true));
    }

    #[test]
    fn the_first_error_is_found_without_reading_up_to_it() {
        let mut model = numbered(KEPT_BYTES);
        let error = Cell::ErrorCell {
            ei: Error::DIV,
            s: 0,
        };
        let sheet_data = &mut model.workbook.worksheets[0].sheet_data;
        sheet_data.insert(90, 1, error);
        for changed in [None, None, Some(Error::NA)] {
            if let Some(ei) = changed {
                // Before the one that is kept, so only a new reading would meet it.
                let sheet_data = &mut model.workbook.worksheets[0].sheet_data;
                sheet_data.insert(80, 1, Cell::ErrorCell { ei, s: 0 });
            }
            let numbers = model.range_numbers(at(1, 1), at(ROWS, 1), at(1, 9));
            let Err(CalcResult::Error { error, origin, .. }) = numbers else {
                panic!("no error");
            };
            assert_eq!((error, origin), (Error::DIV, at(90, 1)));
        }
    }

    // Every list of six of these, where 0 and -0 are equal and only their bits differ.
    #[test]
    fn ordered_numbers_answer_as_the_numbers_read_do() {
        let values = [0.0, -0.0, 2.5, -2.5, 2.5, 1e-300];
        for code in 0..6_usize.pow(6) {
            let read: Vec<f64> = (0..6)
                .map(|at| values[code / 6_usize.pow(at) % 6])
                .collect();
            let as_read = || RangeNumbers::AsRead(read.clone());
            let ordered = || RangeNumbers::Ordered(as_read().in_ascending_order());
            for extreme in [Extreme::Largest, Extreme::Smallest] {
                let [expected, found] =
                    [as_read(), ordered()].map(|numbers| numbers.counted_from(extreme));
                for position in 0..7 {
                    assert_eq!(
                        found.at(position).map(f64::to_bits),
                        expected.at(position).map(f64::to_bits),
                        "{position} of {read:?}"
                    );
                }
            }
            let (as_read, ordered) = (as_read(), ordered());
            for number in [-3.0, -2.5, -0.0, 0.0, 1.0, 2.5, f64::INFINITY] {
                assert_eq!(as_read.around(number), ordered.around(number), "{read:?}");
            }
        }
        assert_eq!(from_largest(&[1.0], usize::MAX), None);
    }
}
