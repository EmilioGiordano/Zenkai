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
    has_array_in_circle: bool,
    // The cells and ranges the formula at `reader` was the first to read.
    first_reads: Vec<(CellKey, (i32, i32))>,
    // Whether it needed a spill that was there from before.
    needed_old_spill: bool,
}

impl SpillReads {
    pub(crate) fn start(&mut self) {
        *self = SpillReads::default();
    }

    pub(crate) fn set_reader(&mut self, place: usize) {
        self.reader = Some(place);
        self.first_reads.clear();
        self.needed_old_spill = false;
    }

    /// Records nothing until `resume` gets what this returns, for a range that is measured and
    /// not read.
    pub(crate) fn pause(&mut self) -> Option<usize> {
        self.reader.take()
    }

    pub(crate) fn resume(&mut self, reader: Option<usize>) {
        self.reader = reader;
    }

    pub(crate) fn finish(&mut self) {
        *self = SpillReads::default();
    }

    pub(crate) fn enter(&mut self, formula: CellKey) {
        if self.reader.is_some() {
            self.open.push(formula);
        }
    }

    pub(crate) fn leave(&mut self) {
        self.open.pop();
    }

    /// The formulas being evaluated from `formula` on: a circle when the last one reads it.
    pub(crate) fn open_from(&self, formula: CellKey) -> &[CellKey] {
        let first = self.open.iter().rposition(|open| *open == formula);
        first.map_or(&[], |first| &self.open[first..])
    }

    pub(crate) fn note_array_in_circle(&mut self) {
        self.has_array_in_circle = true;
    }

    pub(crate) fn has_array_in_circle(&self) -> bool {
        self.has_array_in_circle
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

    pub(crate) fn note_old_spill(&mut self) {
        self.needed_old_spill = true;
    }

    /// Where the areas from `anchor` to each range its evaluation read first end, when it needed
    /// a spill that was there from before.
    pub(crate) fn reaches_of_reads(&self, anchor: CellReferenceIndex) -> Vec<(i32, i32)> {
        if !self.needed_old_spill {
            return Vec::new();
        }
        let ahead = self.first_reads.iter().filter(|(first, last)| {
            first.0 == anchor.sheet && last.0 >= anchor.row && last.1 >= anchor.column
        });
        ahead
            .map(|(first, _)| (first.1.max(anchor.row), first.2.max(anchor.column)))
            .filter(|end| *end != (anchor.row, anchor.column))
            .collect()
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
