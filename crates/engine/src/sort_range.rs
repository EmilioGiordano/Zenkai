// Which rows of the range asked for a sort reads and writes.

use std::collections::HashSet;
use std::ops::ControlFlow;

use ironcalc::base::cell_store::CellStore;
use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::auto_filter::{slice_in, worksheet};
use crate::error::EngineError;
use crate::model::{for_each_within, position, walk_within};
use crate::sort_header::sort_has_header;
use crate::workbook::{Engine, Workbook, area, rejected, row_i32, row_pixels};

// The cells a sort may hold, formatted blanks included, also those it has to write. Each takes 104
// bytes while its row moves, 40 of them kept for the undo: about 104 MB at most.
pub const MAX_SORT_CELLS: u64 = 1_000_000;

fn holds_more_than(sheet_data: &CellStore, range: Range, most: u64) -> bool {
    let mut cells: u64 = 0;
    walk_within(sheet_data, range, false, |_, _, _| {
        cells += 1;
        if cells > most {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    });
    cells > most
}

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
        if let Some(merge) = self
            .merged(sheet)
            .into_iter()
            .find(|merge| merge.intersects(&range))
        {
            return Err(EngineError::MergedCells(merge));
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
        if holds_more_than(sheet_data, sorted, MAX_SORT_CELLS) {
            return Err(EngineError::SortTooManyCells);
        }
        Ok(Some(sorted))
    }

    // Deliberate: Excel guesses the titles from the rows hidden by hand too, though it does not
    // sort them. What a filter left out is not read.
    pub(crate) fn sort_range_has_header(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<bool, EngineError> {
        let filtered_out = self.skipped_rows(sheet, range)?;
        let read: Vec<RowIdx> = (range.start.row.get()..=range.end.row.get())
            .filter(|row| !filtered_out.contains(row))
            .map(|row| RowIdx::clamped(i64::from(row)))
            .collect();
        sort_has_header(self, sheet, range, &read)
    }

    // The rows of `range` that show, and the hidden ones, 0-based. As in Excel, only the first
    // ones are sorted: a hidden row stays in place, whether a filter or the user hid it, and so
    // does one that has no height.
    pub(crate) fn shown_and_hidden_rows(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<(Vec<RowIdx>, HashSet<u32>), EngineError> {
        let rows = row_i32(range.start.row)..=row_i32(range.end.row);
        let ws = worksheet(self.model.get_model(), sheet)?;
        let has_no_height = |row: i32| {
            ws.row_entry(row)
                .is_some_and(|entry| entry.custom_height && row_pixels(entry.height) == 0.0)
        };
        self.model.with_hidden_rows(sheet, |hidden| {
            let hidden = slice_in(hidden, rows.clone());
            let (shown, hidden): (Vec<RowIdx>, Vec<RowIdx>) =
                rows.map(|row| position(row, 1).row).partition(|row| {
                    let row = row_i32(*row);
                    hidden.binary_search(&row).is_err() && !has_no_height(row)
                });
            (shown, hidden.into_iter().map(RowIdx::get).collect())
        })
    }

    // Row formats stay in place, so a blank slot that moves to a row with another one becomes a
    // cell. Only slots of `range` do, so a range of no more slots than the limit always fits.
    pub(crate) fn check_restyled_cells(
        &self,
        sheet: SheetId,
        range: Range,
        moves: &[(i32, i32)],
    ) -> Result<(), EngineError> {
        let restyled = self
            .model
            .cells_reordering_restyles(&area(sheet, range), moves)
            .map_err(rejected)?;
        if restyled == 0 {
            return Ok(());
        }
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        match MAX_SORT_CELLS.checked_sub(restyled) {
            Some(most) if !holds_more_than(sheet_data, range, most) => Ok(()),
            _ => Err(EngineError::SortTooManyCells),
        }
    }
}
