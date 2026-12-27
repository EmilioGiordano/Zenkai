use std::collections::{hash_map::Entry, HashMap, HashSet};

use crate::dependency_index::CellKey;
use crate::expressions::types::CellReferenceIndex;

/// What was read while the formulas that may spill are evaluated, one after the other, by them
/// and by every formula they needed. A spill that reaches a cell read before it was there left
/// an old value in whatever read it, however many formulas away.
#[derive(Default)]
pub(crate) struct SpillReads {
    // The place in the order of the formula being evaluated.
    reader: Option<usize>,
    // The first reader of each.
    cells: HashMap<CellKey, usize>,
    ranges: HashMap<(CellKey, (i32, i32)), usize>,
    grown: Vec<CellReferenceIndex>,
    // The anchors whose cells kept another formula from spilling.
    blockers: HashSet<CellKey>,
    // Those of them that shrank after it.
    freed_by: Vec<CellKey>,
    // The formulas being evaluated, each needed by the one before.
    open: Vec<CellKey>,
    // Where each is in `open`, once a circle was looked for.
    places: Option<HashMap<CellKey, usize>>,
    // Where in `open` are the arrays needed for a cell they spill, but those of a circle found.
    open_spills: Vec<usize>,
    // Whether the next formula is needed for a cell it spills.
    is_for_a_spill: bool,
    // The arrays that were needed for a cell they spill to know what they give, with their size.
    circular: HashMap<CellKey, (i32, i32)>,
    // The cells and ranges the formula at `reader` was the first to read.
    first_reads: Vec<(CellKey, (i32, i32))>,
    // The arrays evaluated for it because it needed a cell they had spilled before.
    old_spills: Vec<CellReferenceIndex>,
}

impl SpillReads {
    pub(crate) fn start(&mut self) {
        *self = SpillReads::default();
    }

    pub(crate) fn set_reader(&mut self, place: usize) {
        self.reader = Some(place);
        self.first_reads.clear();
        self.old_spills.clear();
    }

    pub(crate) fn finish(&mut self) {
        *self = SpillReads::default();
    }

    /// The next formula to be entered or found open is needed for a cell it spills.
    pub(crate) fn follow_spill(&mut self) {
        self.is_for_a_spill = true;
    }

    /// The formula it was for did not need to be evaluated.
    pub(crate) fn forget_spill(&mut self) {
        self.is_for_a_spill = false;
    }

    pub(crate) fn enter(&mut self, formula: CellKey) {
        let is_for_a_spill = std::mem::take(&mut self.is_for_a_spill);
        if self.reader.is_none() {
            return;
        }
        let place = self.open.len();
        self.open.push(formula);
        if is_for_a_spill {
            self.open_spills.push(place);
        }
        if let Some(places) = &mut self.places {
            places.insert(formula, place);
        }
    }

    pub(crate) fn leave(&mut self) {
        let Some(formula) = self.open.pop() else {
            return;
        };
        if self.open_spills.last() == Some(&self.open.len()) {
            self.open_spills.pop();
        }
        if let Some(places) = &mut self.places {
            places.remove(&formula);
        }
    }

    /// The arrays whose spills close the circle found by needing `formula`, which is open, but
    /// those of an earlier circle that are still open.
    pub(crate) fn spills_in_circle(&mut self, formula: CellKey) -> Vec<CellKey> {
        let closes_it = std::mem::take(&mut self.is_for_a_spill);
        let mut spills = Vec::new();
        if closes_it {
            spills.push(formula);
        }
        if self.open_spills.is_empty() {
            return spills;
        }
        let open = &self.open;
        let places = self
            .places
            .get_or_insert_with(|| open.iter().copied().zip(0..).collect());
        let Some(first) = places.get(&formula) else {
            return spills;
        };
        // What makes `formula` itself needed is not part of the circle.
        while let Some(place) = self.open_spills.pop_if(|place| *place > *first) {
            spills.push(self.open[place]);
        }
        spills
    }

    pub(crate) fn note_circular(&mut self, array: CellKey, size: (i32, i32)) {
        if self.reader.is_some() {
            self.circular.insert(array, size);
        }
    }

    pub(crate) fn found_circles(&self) -> bool {
        !self.circular.is_empty()
    }

    pub(crate) fn take_circular(&mut self) -> HashMap<CellKey, (i32, i32)> {
        std::mem::take(&mut self.circular)
    }

    pub(crate) fn record(&mut self, left: CellReferenceIndex, right: CellReferenceIndex) {
        let Some(reader) = self.reader else {
            return;
        };
        let first = (
            left.sheet,
            left.row.min(right.row),
            left.column.min(right.column),
        );
        let last = (left.row.max(right.row), left.column.max(right.column));
        let is_new = if (first.1, first.2) == last {
            insert_first(&mut self.cells, first, reader)
        } else {
            insert_first(&mut self.ranges, (first, last), reader)
        };
        if is_new {
            self.first_reads.push((first, last));
        }
    }

    pub(crate) fn note_old_spill(&mut self, anchor: CellReferenceIndex) {
        if self.reader.is_some() {
            self.old_spills.push(anchor);
        }
    }

    pub(crate) fn old_spills(&self) -> &[CellReferenceIndex] {
        &self.old_spills
    }

    /// Where the areas from `anchor` to each range its evaluation read first end.
    pub(crate) fn reaches_of_reads(
        &self,
        anchor: CellReferenceIndex,
    ) -> impl Iterator<Item = (i32, i32)> + '_ {
        let ahead = self.first_reads.iter().filter(move |(first, last)| {
            first.0 == anchor.sheet && last.0 >= anchor.row && last.1 >= anchor.column
        });
        ahead
            .map(move |(first, _)| (first.1.max(anchor.row), first.2.max(anchor.column)))
            .filter(move |end| *end != (anchor.row, anchor.column))
    }

    /// Notes that the spill of `anchor` reached cells it did not cover before. Reading a cell it
    /// did cover evaluates the anchor first, so that is always up to date.
    pub(crate) fn grew(&mut self, anchor: CellReferenceIndex) {
        if self.reader.is_some() {
            self.grown.push(anchor);
        }
    }

    pub(crate) fn take_grown(&mut self) -> Vec<CellReferenceIndex> {
        std::mem::take(&mut self.grown)
    }

    /// Notes that a cell of the array of `anchor` kept another formula from spilling.
    pub(crate) fn blocked_by(&mut self, anchor: CellKey) {
        if self.reader.is_some() {
            self.blockers.insert(anchor);
        }
    }

    /// Notes that the spill of `anchor` covers less than it did, so that a formula it blocked
    /// before may have room now.
    pub(crate) fn shrank(&mut self, anchor: CellReferenceIndex) {
        let key = (anchor.sheet, anchor.row, anchor.column);
        if self.blockers.contains(&key) {
            self.freed_by.push(key);
        }
    }

    /// The anchors whose spills shrank after they blocked a formula.
    pub(crate) fn take_freed_by(&mut self) -> Vec<CellKey> {
        std::mem::take(&mut self.freed_by)
    }

    /// The place of the first formula that read a cell of the area, itself or through others.
    pub(crate) fn first_reader(
        &self,
        anchor: CellReferenceIndex,
        (width, height): (i32, i32),
    ) -> Option<usize> {
        let CellReferenceIndex { sheet, row, column } = anchor;
        let last_row = row + height - 1;
        let last_column = column + width - 1;
        let of_cells = (row..=last_row)
            .flat_map(|r| (column..=last_column).map(move |c| (sheet, r, c)))
            .filter_map(|cell| self.cells.get(&cell));
        let of_ranges = self
            .ranges
            .iter()
            .filter(|((first, last), _)| {
                first.0 == sheet
                    && first.1 <= last_row
                    && row <= last.0
                    && first.2 <= last_column
                    && column <= last.1
            })
            .map(|(_, reader)| reader);
        of_cells.chain(of_ranges).min().copied()
    }
}

fn insert_first<K: Eq + std::hash::Hash>(
    readers: &mut HashMap<K, usize>,
    read: K,
    reader: usize,
) -> bool {
    match readers.entry(read) {
        Entry::Occupied(_) => false,
        Entry::Vacant(place) => {
            place.insert(reader);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: i32, column: i32) -> CellReferenceIndex {
        CellReferenceIndex {
            sheet: 0,
            row,
            column,
        }
    }

    #[test]
    fn the_first_reader_of_any_cell_of_the_area_is_found() {
        let mut reads = SpillReads::default();
        reads.start();
        reads.set_reader(1);
        reads.record(at(5, 5), at(5, 5));
        reads.record(at(9, 3), at(4, 2));
        reads.set_reader(2);
        reads.record(at(5, 5), at(5, 5));
        reads.record(at(20, 1), at(20, 1));
        assert_eq!(reads.first_reader(at(5, 5), (1, 1)), Some(1));
        assert_eq!(reads.first_reader(at(3, 1), (2, 2)), Some(1));
        assert_eq!(reads.first_reader(at(3, 1), (1, 18)), Some(2));
        assert_eq!(reads.first_reader(at(3, 1), (4, 1)), None);
        assert_eq!(reads.first_reader(at(10, 2), (2, 2)), None);
    }

    #[test]
    fn only_a_spill_that_blocked_a_formula_frees_cells() {
        let mut reads = SpillReads::default();
        reads.start();
        reads.set_reader(0);
        reads.shrank(at(8, 3));
        reads.blocked_by((0, 8, 3));
        reads.shrank(at(9, 3));
        assert!(reads.take_freed_by().is_empty());
        reads.shrank(at(8, 3));
        reads.start();
        assert!(reads.take_freed_by().is_empty());
        reads.set_reader(0);
        reads.blocked_by((0, 8, 3));
        reads.shrank(at(8, 3));
        assert_eq!(reads.take_freed_by(), vec![(0, 8, 3)]);
    }

    #[test]
    fn nothing_is_kept_outside_of_the_evaluation_of_the_spills() {
        let mut reads = SpillReads::default();
        reads.record(at(1, 1), at(1, 1));
        reads.grew(at(1, 1));
        assert_eq!(reads.first_reader(at(1, 1), (1, 1)), None);
        assert!(reads.take_grown().is_empty());
        reads.start();
        reads.set_reader(0);
        reads.record(at(1, 1), at(1, 1));
        reads.finish();
        assert_eq!(reads.first_reader(at(1, 1), (1, 1)), None);
    }
}
