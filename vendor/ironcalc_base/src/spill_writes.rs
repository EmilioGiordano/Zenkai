use crate::{cell_areas::CellArea, expressions::types::CellReferenceIndex, model::Model};

/// The most indexes, totals or ordered ranges that a spill is compared with, a few nanoseconds each:
/// this many cost about what evaluating a formula that spills does. Past it the spill drops them all.
pub(crate) const MAX_COMPARED: usize = 4096;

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
        self.ordered_ranges.forget_reached(&spill);
        // Whole: it also keeps the last used row, which a spill below it moves.
        self.range_totals.forget();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::SpillWrite;
    use crate::calc_result::CalcResult;
    use crate::cell_areas::CellArea;
    use crate::criteria_ranges::AreaValues;
    use crate::expressions::types::CellReferenceIndex;
    use crate::lookup_indexes::{SearchFrom, Vector, Wildcards};
    use crate::model::CellState;
    use crate::test::util::new_empty_model;
    use crate::Model;

    const COLUMN_E: i32 = 5;
    const COLUMN_G: i32 = 7;

    fn at(row: i32, column: i32) -> CellReferenceIndex {
        CellReferenceIndex {
            sheet: 0,
            row,
            column,
        }
    }

    // Starts to keep what is read, as an evaluation does.
    fn start(model: &mut Model) {
        model.criteria_ranges.start_full();
        model.lookup_indexes.start();
        model.range_totals.start();
        model.ordered_ranges.start();
    }

    // Keeps the numbers of the 70 cells down from `first` in order, as two formulas over them do.
    fn order_down(model: &mut Model, first: CellReferenceIndex) -> CellArea {
        let last = at(first.row + 69, first.column);
        for _ in 0..2 {
            assert!(model.range_numbers(first, last, at(1, 9)).is_ok());
        }
        let ordered = area(0, (first.row, first.column), (last.row, last.column));
        assert!(model.ordered_ranges.holds(&ordered));
        ordered
    }

    // What a criteria function keeps of the 1,024 cells down from `first`.
    fn read_down(model: &mut Model, first: CellReferenceIndex) -> AreaValues {
        let values = model.area_values(0, first.row, first.column, 1024, 1);
        for row_offset in 0..1024 {
            model.area_value(&values, row_offset, 0);
        }
        values
    }

    // Searches for 2 in the 50 cells down from `first`, through an index from the second time on.
    fn search_down(model: &mut Model, first: CellReferenceIndex) -> Option<Option<usize>> {
        let vector = Vector::down(first, 50);
        let two = CalcResult::Number(2.0);
        model.indexed_position(vector, Wildcards::Literal, &two, SearchFrom::First)
    }

    fn evaluate_again(model: &mut Model, anchor: CellReferenceIndex) {
        let key = (anchor.sheet, anchor.row, anchor.column);
        model.cells.insert(key, CellState::Pending);
        model.evaluate_cell(anchor);
    }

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

    // In an evaluation, what the tests below keep before a spill is written is kept only by a
    // formula that the spill depends on: any other is read after it, or the evaluation starts
    // again. So they look at what is kept right after each write.
    #[test]
    fn a_new_spill_drops_what_is_kept_of_its_cells() {
        let mut model = new_empty_model();
        model.evaluate();
        model._set("E1", "=SEQUENCE(3)");
        start(&mut model);
        let under = read_down(&mut model, at(2, COLUMN_E));
        let beside = read_down(&mut model, at(2, COLUMN_G));
        let ordered = [COLUMN_E, COLUMN_G].map(|column| order_down(&mut model, at(2, column)));
        for column in [COLUMN_E, COLUMN_G] {
            assert_eq!(search_down(&mut model, at(2, column)), None);
            assert_eq!(search_down(&mut model, at(2, column)), Some(None));
        }
        model.evaluate_cell(at(1, COLUMN_E));
        assert_eq!(model._get_text("E3"), "3");
        assert!(!model.criteria_ranges.holds(&under));
        assert!(model.criteria_ranges.holds(&beside));
        let still_ordered = ordered.map(|area| model.ordered_ranges.holds(&area));
        assert_eq!(still_ordered, [false, true]);
        assert_eq!(search_down(&mut model, at(2, COLUMN_E)), None);
        assert_eq!(search_down(&mut model, at(2, COLUMN_G)), Some(None));
    }

    #[test]
    fn a_spill_evaluated_again_drops_what_is_kept_of_the_cells_it_grows_into() {
        let mut model = new_empty_model();
        model._set("A1", "3");
        model._set("E1", "=SEQUENCE(A1)");
        model.evaluate();
        model._set("A1", "5");
        start(&mut model);
        let under = read_down(&mut model, at(4, COLUMN_E));
        let ordered = order_down(&mut model, at(4, COLUMN_E));
        assert_eq!(search_down(&mut model, at(4, COLUMN_E)), None);
        assert_eq!(search_down(&mut model, at(4, COLUMN_E)), Some(None));
        evaluate_again(&mut model, at(1, COLUMN_E));
        assert_eq!(model._get_text("E5"), "5");
        assert!(!model.criteria_ranges.holds(&under));
        assert!(!model.ordered_ranges.holds(&ordered));
        assert_eq!(search_down(&mut model, at(4, COLUMN_E)), None);
    }

    // It gives an error, so that nothing but the clearing drops them.
    #[test]
    fn a_spill_that_is_cleared_drops_what_is_kept_of_its_cells() {
        let mut model = new_empty_model();
        model._set("A1", "3");
        model._set("E1", "=SEQUENCE(A1)");
        model.evaluate();
        model._set("A1", "-1");
        start(&mut model);
        let under = read_down(&mut model, at(2, COLUMN_E));
        let ordered = order_down(&mut model, at(2, COLUMN_E));
        evaluate_again(&mut model, at(1, COLUMN_E));
        assert_eq!(model._get_text("E1"), "#VALUE!");
        assert_eq!(model._get_text("E2"), "");
        assert!(!model.criteria_ranges.holds(&under));
        assert!(!model.ordered_ranges.holds(&ordered));
    }

    #[test]
    fn an_array_formula_drops_what_is_kept_of_its_cells() {
        for (formula, last) in [("=SEQUENCE(3)*A1", "6"), ("=A1", "2")] {
            let mut model = new_empty_model();
            model._set("A1", "1");
            model
                .set_user_array_formula(0, 1, COLUMN_E, 1, 3, formula)
                .unwrap();
            model.evaluate();
            model._set("A1", "2");
            start(&mut model);
            let under = read_down(&mut model, at(2, COLUMN_E));
            let ordered = order_down(&mut model, at(2, COLUMN_E));
            evaluate_again(&mut model, at(1, COLUMN_E));
            assert_eq!(model._get_text("E3"), last, "{formula}");
            assert!(!model.criteria_ranges.holds(&under), "{formula}");
            assert!(!model.ordered_ranges.holds(&ordered), "{formula}");
        }
    }

    // COUNTIF looks for the last row while the cells of the old spill are only emptied.
    #[test]
    fn the_last_row_is_found_again_after_a_spill_leaves_it() {
        let mut model = new_empty_model();
        model._set("E1", "=IF(COUNTIF(A:A,\"x\")=0,SEQUENCE(900),7)");
        model.evaluate();
        assert_eq!(model._get_text("E900"), "900");
        model._set("A2", "x");
        start(&mut model);
        evaluate_again(&mut model, at(1, COLUMN_E));
        assert_eq!(model._get_text("E1"), "7");
        assert_eq!(model.last_used_row(0), Ok(2));
    }
}
