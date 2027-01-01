use crate::{
    calc_result::CalcResult,
    constants::LAST_COLUMN,
    expressions::{token::Error, types::CellReferenceIndex},
    model::Model,
};

// `Occupied` skips most positions without a cell, which evaluate as empty with no effect, so
// only a function an empty cell adds nothing to may use it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RangeWalk {
    Every,
    Occupied,
}

// The worksheet is read as the walk goes, so a cell that evaluating an earlier one writes,
// such as a spill, is given as a loop over every cell would give it.
pub(crate) struct RangeCells {
    sheet: u32,
    first_column: i32,
    last_column: i32,
    last_row: i32,
    row: i32,
    column: i32,
    // The last row the worksheet held when last read. Reading it reads every row, so it is
    // read only once the range has more rows left than the worksheet holds, and again when
    // the walk passes it, as a spill may have written rows below it.
    worksheet_last_row: Option<i32>,
    // The cells of the row are known to be occupied up to this column, so they are not looked up
    // one by one.
    occupied_to: i32,
}

impl RangeCells {
    pub(crate) fn new(
        model: &Model,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
        cell: CellReferenceIndex,
    ) -> Result<Self, CalcResult> {
        if model.workbook.worksheet(left.sheet).is_err() {
            return Err(CalcResult::new_error(
                Error::ERROR,
                cell,
                format!("Invalid worksheet index: '{}'", left.sheet),
            ));
        }
        Ok(RangeCells {
            sheet: left.sheet,
            first_column: left.column,
            last_column: right.column,
            last_row: right.row,
            row: left.row,
            column: left.column,
            worksheet_last_row: None,
            occupied_to: 0,
        })
    }

    pub(crate) fn next(&mut self, model: &Model, walk: RangeWalk) -> Option<CellReferenceIndex> {
        while self.row <= self.last_row {
            let column = match walk {
                RangeWalk::Every => Some(self.column),
                RangeWalk::Occupied if self.column <= self.occupied_to => Some(self.column),
                RangeWalk::Occupied => {
                    let sheet_data = &model.workbook.worksheets[self.sheet as usize].sheet_data;
                    if self.worksheet_last_row.is_none()
                        && (self.last_row - self.row) as usize > sheet_data.row_count()
                    {
                        self.worksheet_last_row = Some(sheet_data.last_row()?);
                    }
                    if let Some(last_row) = self.worksheet_last_row {
                        if self.row > last_row {
                            let now = sheet_data.last_row()?;
                            if self.row > now {
                                return None;
                            }
                            self.worksheet_last_row = Some(now);
                        }
                    }
                    // Looking up the only cell of a row costs as much as evaluating it.
                    if self.first_column == self.last_column {
                        Some(self.column)
                    } else {
                        let run = sheet_data.next_run(self.row, self.column, self.last_column);
                        run.map(|(first, last)| {
                            self.occupied_to = last;
                            first
                        })
                    }
                }
            };
            match column.filter(|column| *column <= self.last_column) {
                Some(column) => {
                    let reference = CellReferenceIndex {
                        sheet: self.sheet,
                        row: self.row,
                        column,
                    };
                    if column == self.last_column {
                        self.start_next_row();
                    } else {
                        self.column = column + 1;
                    }
                    return Some(reference);
                }
                None => self.start_next_row(),
            }
        }
        None
    }

    fn start_next_row(&mut self) {
        self.row += 1;
        self.column = self.first_column;
        self.occupied_to = 0;
    }
}

impl Model<'_> {
    /// Where the range ends without the rows and columns past the used area of its sheet, all
    /// empty; it keeps at least one of each. A range no taller than the sheet has rows is given
    /// as it is, as finding the used area reads every row.
    pub(crate) fn used_end(
        &self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    ) -> CellReferenceIndex {
        let Ok(worksheet) = self.workbook.worksheet(left.sheet) else {
            return right;
        };
        let is_taller = (right.row - left.row).max(0) as usize >= worksheet.sheet_data.row_count();
        if !is_taller && right.column != LAST_COLUMN {
            return right;
        }
        let used = worksheet.dimension();
        CellReferenceIndex {
            sheet: right.sheet,
            row: right.row.min(used.max_row).max(left.row),
            column: right.column.min(used.max_column).max(left.column),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::util::new_empty_model;

    fn reference(sheet: u32, row: i32, column: i32) -> CellReferenceIndex {
        CellReferenceIndex { sheet, row, column }
    }

    #[test]
    fn a_walk_over_a_missing_sheet_is_an_error() {
        let model = new_empty_model();
        let walk = RangeCells::new(
            &model,
            reference(7, 1, 1),
            reference(7, 2, 2),
            reference(0, 1, 1),
        );
        assert!(matches!(
            walk,
            Err(CalcResult::Error {
                error: Error::ERROR,
                ..
            })
        ));
    }

    #[test]
    fn a_walk_over_occupied_cells_gives_them_in_row_order() {
        let mut model = new_empty_model();
        for cell in ["C5", "A2", "B2", "D9"] {
            model._set(cell, "x");
        }
        let mut walk = RangeCells::new(
            &model,
            reference(0, 1, 1),
            reference(0, 1_048_576, 3),
            reference(0, 1, 5),
        )
        .map_err(|_| ())
        .expect("sheet 0 exists");
        let mut cells = Vec::new();
        while let Some(cell) = walk.next(&model, RangeWalk::Occupied) {
            cells.push((cell.row, cell.column));
        }
        assert_eq!(cells, [(2, 1), (2, 2), (5, 3)]);
    }

    #[test]
    fn a_walk_over_occupied_cells_gives_runs_and_what_follows_them() {
        let mut model = new_empty_model();
        for cell in ["A1", "B1", "C1", "E1", "F1", "H1", "B3", "D4"] {
            model._set(cell, "x");
        }
        let walked = |left: (i32, i32), right: (i32, i32)| {
            let mut walk = RangeCells::new(
                &model,
                reference(0, left.0, left.1),
                reference(0, right.0, right.1),
                reference(0, 1, 9),
            )
            .map_err(|_| ())
            .expect("sheet 0 exists");
            let mut cells = Vec::new();
            while let Some(cell) = walk.next(&model, RangeWalk::Occupied) {
                cells.push((cell.row, cell.column));
            }
            cells
        };
        assert_eq!(
            walked((1, 2), (1_048_576, 5)),
            [(1, 2), (1, 3), (1, 5), (3, 2), (4, 4)]
        );
        assert_eq!(walked((1, 1), (2, 3)), [(1, 1), (1, 2), (1, 3)]);
        // Every row of a single column, and none below the worksheet's last one.
        assert_eq!(
            walked((1, 2), (1_048_576, 2)),
            [(1, 2), (2, 2), (3, 2), (4, 2)]
        );
    }

    // What a walk over A1:F12 gives that is not empty, when `edit` runs once it has given `at`.
    fn walked_with_edit(walk: RangeWalk, at: (i32, i32), edit: fn(&mut Model)) -> Vec<(i32, i32)> {
        let mut model = new_empty_model();
        for cell in ["A1", "B1", "C1", "B3"] {
            model._set(cell, "x");
        }
        let mut cells = RangeCells::new(
            &model,
            reference(0, 1, 1),
            reference(0, 12, 6),
            reference(0, 1, 9),
        )
        .map_err(|_| ())
        .expect("sheet 0 exists");
        let mut given = Vec::new();
        while let Some(cell) = cells.next(&model, walk) {
            if matches!(model.evaluate_cell(cell), CalcResult::EmptyCell) {
                continue;
            }
            given.push((cell.row, cell.column));
            if given.last() == Some(&at) {
                edit(&mut model);
            }
        }
        given
    }

    #[test]
    fn a_walk_over_occupied_cells_sees_what_changes_under_way() {
        type Case = (
            &'static str,
            (i32, i32),
            fn(&mut Model),
            &'static [(i32, i32)],
        );
        let cases: [Case; 7] = [
            (
                "a cell of the run is cleared",
                (1, 1),
                |model| {
                    model.workbook.worksheets[0].sheet_data.remove(1, 2);
                },
                &[(1, 1), (1, 3), (3, 2)],
            ),
            (
                "the cell after the run is written",
                (1, 1),
                |model| model._set("D1", "x"),
                &[(1, 1), (1, 2), (1, 3), (1, 4), (3, 2)],
            ),
            (
                "a cell past a gap after the run is written",
                (1, 3),
                |model| model._set("E1", "x"),
                &[(1, 1), (1, 2), (1, 3), (1, 5), (3, 2)],
            ),
            (
                "a later row is written",
                (1, 2),
                |model| model._set("E2", "x"),
                &[(1, 1), (1, 2), (1, 3), (2, 5), (3, 2)],
            ),
            (
                "the sheet grows before its last row is reached",
                (1, 1),
                |model| model._set("D9", "x"),
                &[(1, 1), (1, 2), (1, 3), (3, 2), (9, 4)],
            ),
            (
                "the sheet grows from its last row",
                (3, 2),
                |model| model._set("F12", "x"),
                &[(1, 1), (1, 2), (1, 3), (3, 2), (12, 6)],
            ),
            (
                "the last row is emptied",
                (1, 1),
                |model| {
                    model.workbook.worksheets[0].sheet_data.remove(3, 2);
                },
                &[(1, 1), (1, 2), (1, 3)],
            ),
        ];
        for (name, at, edit, expected) in cases {
            let every = walked_with_edit(RangeWalk::Every, at, edit);
            assert_eq!(every, expected, "{name}, every cell");
            let occupied = walked_with_edit(RangeWalk::Occupied, at, edit);
            assert_eq!(occupied, expected, "{name}, occupied cells");
        }
    }

    #[test]
    fn the_used_end_leaves_out_what_is_past_the_last_cell() {
        let mut model = new_empty_model();
        model._set("B2", "x");
        model._set("D9", "x");
        let end = |left: (i32, i32), right: (i32, i32)| {
            let end = model.used_end(reference(0, left.0, left.1), reference(0, right.0, right.1));
            (end.row, end.column)
        };
        assert_eq!(end((1, 1), (1_048_576, 1)), (9, 1));
        assert_eq!(end((1, 1), (2, 16_384)), (2, 4));
        assert_eq!(end((3, 2), (500, 9)), (9, 4));
        assert_eq!(end((20, 6), (1_048_576, 6)), (20, 6));
        // As many rows as the sheet has.
        assert_eq!(end((4, 1), (5, 2)), (5, 2));
        assert_eq!(end((5, 1), (5, 2)), (5, 2));
    }
}
