// Which rows of the range asked for a sort reads and writes.

use std::ops::ControlFlow;

use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, ColIdx, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{for_each_within, position, walk_within};
use crate::workbook::{Engine, Workbook, rejected};

// The cells a sort may hold, formatted blanks included. Each takes 104 bytes while its row moves,
// 40 of them kept for the undo: about 104 MB at most.
pub const MAX_SORT_CELLS: u64 = 1_000_000;

impl Workbook {
    // `range` down to its last row with contents, None without any. The rows below are blank in
    // the key, so they would all end last and in the order they have: a sort that leaves them out
    // gives the same sheet.
    pub(crate) fn sorted_range(
        &self,
        sheet: SheetId,
        range: Range,
        key: ColIdx,
    ) -> Result<Option<Range>, EngineError> {
        if !(range.start.col..=range.end.col).contains(&key) {
            return Err(EngineError::KeyColumnOutside(key));
        }
        // Excel refuses too: merged areas would stay put while their contents move.
        if self
            .merged(sheet)
            .iter()
            .any(|merge| merge.intersects(&range))
        {
            return Err(rejected(
                "cells in the range are merged; unmerge them before sorting".to_string(),
            ));
        }
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        let mut last_row = None;
        for_each_within(sheet_data, range, |row, _, cell| {
            if !matches!(cell, Cell::EmptyCell { .. }) {
                last_row = last_row.max(Some(row));
            }
        });
        let Some(last_row) = last_row else {
            return Ok(None);
        };
        let end = CellPos::new(position(last_row, 1).row, range.end.col);
        let sorted = Range::new(range.start, end);
        let mut cells: u64 = 0;
        walk_within(sheet_data, sorted, false, |_, _, _| {
            cells += 1;
            if cells > MAX_SORT_CELLS {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        if cells > MAX_SORT_CELLS {
            return Err(EngineError::SortTooManyCells);
        }
        Ok(Some(sorted))
    }
}
