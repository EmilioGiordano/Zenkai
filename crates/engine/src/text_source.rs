// Text to Columns, reading: every source row's shown text split into pieces, within a
// memory budget, with progress and cancellation.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use ironcalc::base::types::{Cell, CellType};
use zenkai_types::{Range, RowIdx, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{for_each_within, position};
use crate::text_split::split_line;
use crate::text_to_columns::{SplitRefusal, TextToColumns};
use crate::workbook::{Engine, Workbook, col_i32, rejected};

// Per written cell: its piece, its input and the undo step's copy of the input, as strings;
// the undo step's old cell and the paste's map of old cells by place.
const SPLIT_CELL_BYTES: u64 =
    (3 * size_of::<String>() + 2 * size_of::<Option<Cell>>() + size_of::<(i32, i32)>()) as u64;
// The text of each piece is held as the piece, the input, the pasted text and the undo step.
const SPLIT_TEXT_COPIES: u64 = 4;
const SPLIT_BUDGET_BYTES: u64 = 1024 * 1024 * 1024;

pub(crate) fn within_budget(cells: u64, text_bytes: u64) -> bool {
    cells
        .saturating_mul(SPLIT_CELL_BYTES)
        .saturating_add(text_bytes.saturating_mul(SPLIT_TEXT_COPIES))
        <= SPLIT_BUDGET_BYTES
}

pub(crate) struct SourceRow {
    pub(crate) row: RowIdx,
    pub(crate) pieces: Vec<String>,
    pub(crate) formula: bool,
}

pub(crate) struct SourceRows {
    pub(crate) source: Range,
    pub(crate) rows: Vec<SourceRow>,
    pub(crate) widest: usize,
    pub(crate) text_bytes: u64,
    pub(crate) not_text: u64,
    pub(crate) preview_widest: usize,
}

pub(crate) fn unless_cancelled(cancel: &AtomicBool) -> Result<(), EngineError> {
    if cancel.load(Ordering::Relaxed) {
        Err(EngineError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn offset_of(row: RowIdx, from: RowIdx) -> i64 {
    i64::from(row.get()) - i64::from(from.get())
}

impl Workbook {
    // Only text cells are split. Numbers, dates, booleans and errors are left exactly as
    // they are and counted in `not_text`; blank cells are never counted.
    pub(crate) fn split_source(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        cancel: &AtomicBool,
        rows_read: &AtomicU32,
    ) -> Result<SourceRows, EngineError> {
        if job.source.cols() != 1 {
            return Err(SplitRefusal::SeveralColumns.into());
        }
        let source = job
            .source
            .clip_to(self.used_end(sheet))
            .ok_or(SplitRefusal::Nothing)?;
        let mut cells: Vec<(i32, bool, CellType)> = Vec::new();
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        for_each_within(sheet_data, source, |row, _, cell| {
            if !matches!(cell, Cell::EmptyCell { .. }) {
                cells.push((row, cell.has_formula(), cell.get_type()));
            }
        });
        cells.sort_unstable_by_key(|(row, _, _)| *row);
        let mut found = SourceRows {
            source,
            rows: Vec::new(),
            widest: 0,
            text_bytes: 0,
            not_text: 0,
            preview_widest: 0,
        };
        let mut pieces_read: u64 = 0;
        for (row, formula, kind) in cells {
            unless_cancelled(cancel)?;
            let pos = position(row, col_i32(source.start.col));
            rows_read.store(
                u32::try_from(offset_of(pos.row, source.start.row) + 1).unwrap_or(u32::MAX),
                Ordering::Relaxed,
            );
            let text = self
                .formatted_text(sheet, pos)
                .ok_or_else(|| rejected(format!("cell {pos} could not be read")))?;
            if text.is_empty() {
                continue;
            }
            if kind != CellType::Text {
                found.not_text += 1;
                continue;
            }
            let pieces = split_line(&text, &job.split).map_err(|_| SplitRefusal::PastLastColumn)?;
            pieces_read += pieces.len() as u64;
            found.text_bytes += pieces.iter().map(|piece| piece.len() as u64).sum::<u64>();
            if !within_budget(pieces_read, found.text_bytes) {
                return Err(SplitRefusal::TooLarge.into());
            }
            found.widest = found.widest.max(pieces.len());
            if offset_of(pos.row, source.start.row) < 100 {
                found.preview_widest = found.preview_widest.max(pieces.len());
            }
            found.rows.push(SourceRow {
                row: pos.row,
                pieces,
                formula,
            });
        }
        rows_read.store(source.rows(), Ordering::Relaxed);
        if found.rows.is_empty() {
            return Err(SplitRefusal::Nothing.into());
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_holds_exactly_as_many_cells_and_bytes_as_it_names() {
        let cells = SPLIT_BUDGET_BYTES / SPLIT_CELL_BYTES;
        assert!(within_budget(cells, 0));
        assert!(!within_budget(cells + 1, 0));
        let bytes = SPLIT_BUDGET_BYTES / SPLIT_TEXT_COPIES;
        assert!(within_budget(0, bytes));
        assert!(!within_budget(0, bytes + 1));
        assert!(!within_budget(u64::MAX, u64::MAX));
    }
}
