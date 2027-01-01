use crate::{cell_areas::CellArea, expressions::types::CellReferenceIndex, model::Model};

/// The cells an array formula writes or clears around its anchor, the first cell of `area`. The
/// anchor is left out: as the cell of any formula, its value is read only once it is final.
#[derive(Clone, Copy)]
pub(crate) struct SpillWrite {
    area: CellArea,
}

impl SpillWrite {
    /// `None` for an array of one cell, which has no more than its anchor.
    pub(crate) fn of(
        anchor: CellReferenceIndex,
        (width, height): (i32, i32),
    ) -> Option<SpillWrite> {
        let CellReferenceIndex { sheet, row, column } = anchor;
        (width > 1 || height > 1).then(|| SpillWrite {
            area: CellArea {
                sheet,
                first: (row, column),
                last: (
                    row.saturating_add(height - 1),
                    column.saturating_add(width - 1),
                ),
            },
        })
    }

    pub(crate) fn reaches(&self, read: &CellArea) -> bool {
        let anchor = CellArea {
            last: self.area.first,
            ..self.area
        };
        self.area
            .common(read)
            .is_some_and(|common| common != anchor)
    }
}

impl Model<'_> {
    /// Drops what this evaluation keeps of the cells that the array formula at `anchor` is about
    /// to write or clear over `size`, its width and height. To call before they change.
    pub(crate) fn forget_cells_of_spill(&mut self, anchor: CellReferenceIndex, size: (i32, i32)) {
        let Some(spill) = SpillWrite::of(anchor, size) else {
            return;
        };
        self.criteria_ranges.forget_reached(&spill);
        self.lookup_indexes.forget_reached(&spill);
        // Whole: it also keeps the last used row, which a spill below it moves.
        self.range_totals.forget();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::SpillWrite;
    use crate::cell_areas::CellArea;
    use crate::expressions::types::CellReferenceIndex;

    fn spill(width: i32, height: i32) -> Option<SpillWrite> {
        let anchor = CellReferenceIndex {
            sheet: 1,
            row: 5,
            column: 3,
        };
        SpillWrite::of(anchor, (width, height))
    }

    fn area(sheet: u32, first: (i32, i32), last: (i32, i32)) -> CellArea {
        CellArea { sheet, first, last }
    }

    #[test]
    fn an_array_of_one_cell_writes_no_other() {
        assert!(spill(1, 1).is_none());
    }

    #[test]
    fn a_spill_reaches_what_holds_a_cell_of_it_besides_its_anchor() {
        let spill = spill(2, 3).unwrap();
        for (read, is_reached) in [
            (area(1, (7, 4), (7, 4)), true),
            (area(1, (1, 4), (1_048_576, 4)), true),
            (area(1, (1, 1), (5, 3)), false),
            (area(1, (1, 1), (6, 3)), true),
            (area(1, (5, 1), (5, 4)), true),
            (area(1, (8, 1), (9, 9)), false),
            (area(1, (1, 5), (1_048_576, 5)), false),
            (area(0, (5, 3), (7, 4)), false),
        ] {
            assert_eq!(spill.reaches(&read), is_reached, "{read:?}");
        }
    }
}
