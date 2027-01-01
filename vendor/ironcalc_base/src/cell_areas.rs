use std::collections::HashSet;

use crate::{dependency_index::CellKey, expressions::types::Area};

/// The least cells kept as one area. Fewer cost about the same one by one, and small areas
/// would take the room of the few that matter.
// Small in the crate's own tests, so that a few cells make an area.
pub(crate) const MIN_AREA_CELLS: usize = if cfg!(test) { 4 } else { 256 };

/// The most areas kept together. Each cell looked up is compared with all of them, about a
/// nanosecond each, so this many cost a cell what one look in a hash set of cells does.
pub(crate) const MAX_AREAS: usize = 32;

/// A block of cells of a sheet, both corners (row, column) in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CellArea {
    pub(crate) sheet: u32,
    pub(crate) first: (i32, i32),
    pub(crate) last: (i32, i32),
}

impl CellArea {
    pub(crate) fn of_cell((sheet, row, column): CellKey) -> CellArea {
        CellArea {
            sheet,
            first: (row, column),
            last: (row, column),
        }
    }

    /// `None` when `area` holds no cell.
    pub(crate) fn of(area: &Area) -> Option<CellArea> {
        (area.width > 0 && area.height > 0).then(|| CellArea {
            sheet: area.sheet,
            first: (area.row, area.column),
            last: (
                area.row.saturating_add(area.height - 1),
                area.column.saturating_add(area.width - 1),
            ),
        })
    }

    pub(crate) fn count(&self) -> usize {
        let lines = |first: i32, last: i32| (i64::from(last) - i64::from(first) + 1) as usize;
        lines(self.first.0, self.last.0).saturating_mul(lines(self.first.1, self.last.1))
    }

    pub(crate) fn contains(&self, (sheet, row, column): CellKey) -> bool {
        sheet == self.sheet
            && (self.first.0..=self.last.0).contains(&row)
            && (self.first.1..=self.last.1).contains(&column)
    }

    pub(crate) fn covers(&self, other: &CellArea) -> bool {
        self.common(other) == Some(*other)
    }

    /// The cells in both.
    pub(crate) fn common(&self, other: &CellArea) -> Option<CellArea> {
        let common = CellArea {
            sheet: self.sheet,
            first: (
                self.first.0.max(other.first.0),
                self.first.1.max(other.first.1),
            ),
            last: (self.last.0.min(other.last.0), self.last.1.min(other.last.1)),
        };
        (self.sheet == other.sheet && common.first.0 <= common.last.0)
            .then_some(common)
            .filter(|common| common.first.1 <= common.last.1)
    }

    /// The cells that are not in `other`, as the rows above and below it and the columns
    /// beside it.
    pub(crate) fn without(&self, other: &CellArea) -> Vec<CellArea> {
        let Some(hole) = self.common(other) else {
            return vec![*self];
        };
        let mut rest = Vec::new();
        if self.first.0 < hole.first.0 {
            rest.push(CellArea {
                last: (hole.first.0 - 1, self.last.1),
                ..*self
            });
        }
        if hole.last.0 < self.last.0 {
            rest.push(CellArea {
                first: (hole.last.0 + 1, self.first.1),
                ..*self
            });
        }
        if self.first.1 < hole.first.1 {
            rest.push(CellArea {
                first: (hole.first.0, self.first.1),
                last: (hole.last.0, hole.first.1 - 1),
                ..*self
            });
        }
        if hole.last.1 < self.last.1 {
            rest.push(CellArea {
                first: (hole.first.0, hole.last.1 + 1),
                last: (hole.last.0, self.last.1),
                ..*self
            });
        }
        rest
    }

    /// Every cell, by row and column.
    pub(crate) fn cells(&self) -> impl Iterator<Item = CellKey> {
        let CellArea { sheet, first, last } = *self;
        (first.0..=last.0)
            .flat_map(move |row| (first.1..=last.1).map(move |column| (sheet, row, column)))
    }
}

/// Cells, the many of a large edit kept as the areas they fill.
#[derive(Default)]
pub(crate) struct CellSet {
    // No two share a cell, nor does one hold any of `cells`.
    areas: Vec<CellArea>,
    cells: HashSet<CellKey>,
}

impl CellSet {
    pub(crate) fn areas(&self) -> &[CellArea] {
        &self.areas
    }

    /// The cells outside every area.
    pub(crate) fn single_cells(&self) -> &HashSet<CellKey> {
        &self.cells
    }

    pub(crate) fn len(&self) -> usize {
        self.areas.iter().map(CellArea::count).sum::<usize>() + self.cells.len()
    }

    pub(crate) fn contains(&self, cell: CellKey) -> bool {
        self.areas.iter().any(|area| area.contains(cell)) || self.cells.contains(&cell)
    }

    pub(crate) fn has_any_in(&self, area: &CellArea) -> bool {
        self.areas.iter().any(|own| own.common(area).is_some())
            || self.cells.iter().any(|cell| area.contains(*cell))
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = CellKey> + '_ {
        self.areas
            .iter()
            .flat_map(CellArea::cells)
            .chain(self.cells.iter().copied())
    }

    /// Whether the cell was not there.
    pub(crate) fn insert(&mut self, cell: CellKey) -> bool {
        !self.areas.iter().any(|area| area.contains(cell)) && self.cells.insert(cell)
    }

    pub(crate) fn remove_single(&mut self, cell: CellKey) {
        self.cells.remove(&cell);
    }

    /// The parts of `area` in none of the areas.
    pub(crate) fn outside_areas(&self, area: CellArea) -> Vec<CellArea> {
        self.areas.iter().fold(vec![area], |parts, own| {
            parts.iter().flat_map(|part| part.without(own)).collect()
        })
    }

    /// Keeps `area`, which shares no cell with the areas kept, as one more of them. False,
    /// changing nothing, when its cells have to be kept one by one.
    pub(crate) fn insert_area(&mut self, area: CellArea) -> bool {
        if area.count() < MIN_AREA_CELLS || self.areas.len() >= MAX_AREAS {
            return false;
        }
        self.cells.retain(|cell| !area.contains(*cell));
        self.areas.push(area);
        true
    }
}

impl FromIterator<CellKey> for CellSet {
    fn from_iter<T: IntoIterator<Item = CellKey>>(cells: T) -> CellSet {
        CellSet {
            areas: Vec::new(),
            cells: cells.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(first: (i32, i32), last: (i32, i32)) -> CellArea {
        CellArea {
            sheet: 0,
            first,
            last,
        }
    }

    #[test]
    fn what_is_left_of_an_area_is_each_cell_outside_the_other_once() {
        let whole = area((3, 3), (8, 7));
        for other in [
            area((1, 1), (2, 9)),
            area((5, 4), (6, 5)),
            area((1, 1), (4, 4)),
            area((3, 5), (8, 5)),
            area((6, 1), (9, 9)),
            area((1, 1), (9, 9)),
            CellArea { sheet: 1, ..whole },
        ] {
            let mut left: Vec<CellKey> = whole
                .without(&other)
                .iter()
                .flat_map(CellArea::cells)
                .collect();
            left.sort_unstable();
            let expected: Vec<CellKey> = whole
                .cells()
                .filter(|cell| !other.contains(*cell))
                .collect();
            assert_eq!(left, expected, "without {other:?}");
            assert_eq!(
                whole.covers(&other),
                other == area((5, 4), (6, 5)) || other == area((3, 5), (8, 5))
            );
        }
    }

    #[test]
    fn a_set_holds_each_cell_once_whether_it_is_in_an_area_or_not() {
        let mut set: CellSet = [(0, 1, 1), (0, 9, 9)].into_iter().collect();
        assert!(set.insert_area(area((1, 1), (4, 1))));
        assert_eq!(set.len(), 5);
        assert!(!set.insert((0, 2, 1)));
        assert!(set.insert((0, 5, 1)));
        assert!(!set.insert_area(area((20, 1), (22, 1))));
        assert_eq!(
            set.outside_areas(area((3, 1), (7, 1))),
            [area((5, 1), (7, 1))]
        );
        let mut cells: Vec<CellKey> = set.iter().collect();
        cells.sort_unstable();
        assert_eq!(
            cells,
            [
                (0, 1, 1),
                (0, 2, 1),
                (0, 3, 1),
                (0, 4, 1),
                (0, 5, 1),
                (0, 9, 9)
            ]
        );
        assert!(cells.iter().all(|cell| set.contains(*cell)));
        assert!(!set.contains((1, 1, 1)) && !set.contains((0, 6, 1)));
        assert!(set.has_any_in(&area((4, 1), (4, 9))) && set.has_any_in(&area((9, 9), (9, 9))));
        assert!(!set.has_any_in(&area((6, 1), (8, 9))));
    }

    #[test]
    fn a_set_keeps_no_more_areas_than_allowed() {
        let mut set = CellSet::default();
        let nth = |at: usize| area((at as i32 * 10 + 1, 1), (at as i32 * 10 + 4, 1));
        for at in 0..MAX_AREAS {
            assert!(set.insert_area(nth(at)));
        }
        assert!(!set.insert_area(nth(MAX_AREAS)));
    }
}
