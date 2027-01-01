// What a sort and Remove Duplicates take along with the cells they move: notes, with their
// threaded comments, and links. As measured in Excel, the rest that names cells (validations,
// conditional formats, drawings) stays; threads were not measured and follow their note.

use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

use crate::model::position;

#[derive(Clone, Debug)]
enum MovedRows {
    // Each row that ends on another one, by the row it comes from.
    Sorted(Vec<(RowIdx, RowIdx)>),
    // Ascending; the rows below them go up, down to `last`.
    Removed { removed: Vec<RowIdx>, last: RowIdx },
}

#[derive(Clone, Debug)]
pub(crate) struct RowMoves {
    first_column: ColIdx,
    last_column: ColIdx,
    rows: MovedRows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landing {
    On(Range),
    Removed,
    // Its cells would end apart.
    Split,
}

fn row_of(row: i32) -> RowIdx {
    position(row, 1).row
}

impl RowMoves {
    // `moves` are the 1-based `(source, target)` rows of a permutation within `range`.
    pub(crate) fn sorted(range: Range, moves: &[(i32, i32)]) -> RowMoves {
        let mut rows: Vec<(RowIdx, RowIdx)> = moves
            .iter()
            .filter(|(source, target)| source != target)
            .map(|(source, target)| (row_of(*source), row_of(*target)))
            .collect();
        rows.sort_unstable();
        RowMoves {
            first_column: range.start.col,
            last_column: range.end.col,
            rows: MovedRows::Sorted(rows),
        }
    }

    // `removed` are 1-based rows of `range`, ascending.
    pub(crate) fn removed(range: Range, removed: &[i32]) -> RowMoves {
        RowMoves {
            first_column: range.start.col,
            last_column: range.end.col,
            rows: MovedRows::Removed {
                removed: removed.iter().map(|row| row_of(*row)).collect(),
                last: range.end.row,
            },
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        match &self.rows {
            MovedRows::Sorted(rows) => rows.is_empty(),
            MovedRows::Removed { removed, .. } => removed.is_empty(),
        }
    }

    // None when the row of the cell was removed.
    pub(crate) fn cell(&self, at: CellPos) -> Option<CellPos> {
        if !(self.first_column..=self.last_column).contains(&at.col) {
            return Some(at);
        }
        let row = match &self.rows {
            MovedRows::Sorted(rows) => rows
                .binary_search_by_key(&at.row, |(source, _)| *source)
                .map_or(at.row, |found| rows[found].1),
            MovedRows::Removed { last, .. } if at.row > *last => at.row,
            MovedRows::Removed { removed, .. } => {
                let above = removed.binary_search(&at.row).err()?;
                RowIdx::clamped(i64::from(at.row.get()) - above as i64)
            }
        };
        Some(CellPos::new(row, at.col))
    }

    pub(crate) fn range(&self, range: Range) -> Landing {
        let apart = range.end.col < self.first_column || range.start.col > self.last_column;
        if apart || !self.moves_any(range.start.row, range.end.row) {
            return Landing::On(range);
        }
        let whole = range.start.row == range.end.row
            && range.start.col >= self.first_column
            && range.end.col <= self.last_column;
        if !whole {
            return Landing::Split;
        }
        match (self.cell(range.start), self.cell(range.end)) {
            (Some(start), Some(end)) => Landing::On(Range::new(start, end)),
            _ => Landing::Removed,
        }
    }

    fn moves_any(&self, first: RowIdx, end: RowIdx) -> bool {
        match &self.rows {
            MovedRows::Sorted(rows) => {
                let next = rows.partition_point(|(source, _)| *source < first);
                rows.get(next).is_some_and(|(source, _)| *source <= end)
            }
            MovedRows::Removed { removed, last } => {
                first <= *last && removed.first().is_some_and(|top| *top <= end)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    #[test]
    fn a_sort_moves_only_the_cells_of_its_rows_and_columns() {
        let moves = RowMoves::sorted(range("B2:C5"), &[(5, 2), (3, 3), (2, 5)]);
        for (from, to) in [
            ("B2", "B5"),
            ("C5", "C2"),
            ("B3", "B3"),
            ("B4", "B4"),
            ("A2", "A2"),
            ("D5", "D5"),
            ("B6", "B6"),
        ] {
            assert_eq!(moves.cell(at(from)), Some(at(to)), "{from}");
        }
    }

    #[test]
    fn removed_rows_go_and_those_below_come_up() {
        let moves = RowMoves::removed(range("A1:B6"), &[2, 4]);
        for (from, to) in [
            ("A1", Some("A1")),
            ("A2", None),
            ("A3", Some("A2")),
            ("B4", None),
            ("B6", Some("B4")),
            ("B7", Some("B7")),
            ("C2", Some("C2")),
        ] {
            assert_eq!(moves.cell(at(from)), to.map(at), "{from}");
        }
    }

    #[test]
    fn a_range_moves_whole_or_is_split() {
        let sorted = RowMoves::sorted(range("A1:C5"), &[(1, 3), (2, 2), (3, 1)]);
        let removed = RowMoves::removed(range("A1:C5"), &[2]);
        for (moves, from, landing) in [
            (&sorted, "A1:C1", Landing::On(range("A3:C3"))),
            (&sorted, "A1:D1", Landing::Split),
            (&sorted, "A2:D2", Landing::On(range("A2:D2"))),
            (&sorted, "A3:A9", Landing::Split),
            (&sorted, "A4:A9", Landing::On(range("A4:A9"))),
            (&sorted, "D1:E9", Landing::On(range("D1:E9"))),
            (&removed, "A1:A1", Landing::On(range("A1"))),
            (&removed, "A2:B2", Landing::Removed),
            (&removed, "A1:A3", Landing::Split),
            (&removed, "A4:B4", Landing::On(range("A3:B3"))),
            (&removed, "A6:B9", Landing::On(range("A6:B9"))),
        ] {
            assert_eq!(moves.range(range(from)), landing, "{from}");
        }
    }
}
