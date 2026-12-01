// Excel's Convert Text to Columns on one column of a sheet: every source row's shown text is
// split and converted, then written as static values into the block from the destination
// rightwards, as one undo step. Rows whose source cell shows nothing are left alone.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, GoToTarget, MAX_COLS, MAX_ROWS, Range, SheetId, parse_go_to};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{for_each_within, position};
use crate::text_convert::{ColumnFormat, NumberMarks};
use crate::text_source::{SourceRows, offset_of, within_budget};
use crate::text_split::Split;
use crate::text_write::BlockWrite;
use crate::workbook::{Engine, Workbook, col_i32, row_i32};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SplitRefusal {
    #[error("Text to Columns converts one column at a time; select cells in a single column")]
    SeveralColumns,
    #[error("no data was selected to convert")]
    Nothing,
    #[error("the destination must be on the same sheet as the selected cells")]
    OtherSheet,
    #[error("the destination is not a valid cell reference")]
    InvalidDestination,
    #[error(
        "the destination overlaps the selected cells; use their first cell or cells outside them"
    )]
    Overlap,
    #[error("the converted data would go past the last column of the sheet")]
    PastLastColumn,
    #[error("the converted data would go past the last row of the sheet")]
    PastLastRow,
    #[error("every column is skipped, so there is nothing to write")]
    EverySkipped,
    #[error("cells {0} are merged; unmerge them or choose other cells")]
    Merged(Range),
    #[error("the array in {0} can only change whole")]
    Array(Range),
    #[error("a filter hides rows there; clear the filter first")]
    Filtered,
    #[error("the conversion would write more than fits in memory at once")]
    TooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextToColumns {
    pub source: Range,
    pub destination: CellPos,
    pub split: Split,
    // By piece, from the first; pieces past the list are General.
    pub formats: Vec<ColumnFormat>,
    pub marks: NumberMarks,
}

impl TextToColumns {
    // Excel's Finish on step 1: Delimited on Tab, every column General, into the first cell.
    pub fn new(source: Range) -> TextToColumns {
        TextToColumns {
            source,
            destination: source.start,
            split: Split::default(),
            formats: Vec::new(),
            marks: NumberMarks::default(),
        }
    }

    pub(crate) fn format(&self, piece: usize) -> ColumnFormat {
        self.formats.get(piece).copied().unwrap_or_default()
    }
}

// What a conversion would do, from a scan of every selected row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitPlan {
    // The selection, cut at the end of the sheet's used range.
    pub source: Range,
    // Source rows that show text and are converted.
    pub rows: u32,
    // Pieces of the row that splits into the most.
    pub widest: u16,
    // From the destination, as many rows as the source and `widest` columns.
    pub block: Range,
    // Cells with contents, other than the source's own, that the conversion replaces or empties.
    pub overwritten: u64,
    // Source formulas that become the values they show.
    pub formulas: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitDone {
    pub plan: SplitPlan,
    // The rectangles written, which skipped columns and rows left alone separate.
    pub changed: Vec<Range>,
}

// Neighbouring pieces that are written, as (first piece, count).
pub(crate) fn column_runs(job: &TextToColumns, widest: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for piece in (0..widest).filter(|piece| job.format(*piece) != ColumnFormat::Skip) {
        match runs.last_mut() {
            Some((first, count)) if *first + *count == piece => *count += 1,
            _ => runs.push((piece, 1)),
        }
    }
    runs
}

impl Workbook {
    // The cell a typed destination names: `B2`, `$B$2`, `Sheet1!B2` or the first cell of a
    // range, on `sheet` only.
    pub fn text_to_columns_destination(
        &self,
        sheet: SheetId,
        reference: &str,
    ) -> Result<CellPos, SplitRefusal> {
        let Some(GoToTarget::Cells {
            sheet: named,
            range,
        }) = parse_go_to(reference)
        else {
            return Err(SplitRefusal::InvalidDestination);
        };
        if let Some(name) = named {
            let name = name.to_lowercase();
            let named = self
                .sheets()
                .into_iter()
                .find(|info| info.name.to_lowercase() == name)
                .ok_or(SplitRefusal::InvalidDestination)?;
            if named.id != sheet {
                return Err(SplitRefusal::OtherSheet);
            }
        }
        Ok(range.start)
    }

    // Reads the whole selection without writing anything, for the warning shown before
    // Finish. Raising `cancel` stops it with `Cancelled`; `rows_read` counts the source rows
    // read so far, of `job.source`'s.
    pub fn plan_text_to_columns(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        cancel: &AtomicBool,
        rows_read: &AtomicU32,
    ) -> Result<SplitPlan, EngineError> {
        let rows = self.split_source(sheet, job, cancel, rows_read)?;
        self.checked_plan(sheet, job, &rows)
    }

    // Plans again on the sheet as it is now, then writes, as one undo step. A cancel is
    // honoured until the write starts, leaving the sheet untouched; the write is one engine
    // paste per rectangle and runs to its end.
    pub fn text_to_columns(
        &mut self,
        sheet: SheetId,
        job: &TextToColumns,
        cancel: &AtomicBool,
        rows_read: &AtomicU32,
    ) -> Result<SplitDone, EngineError> {
        let rows = self.split_source(sheet, job, cancel, rows_read)?;
        let plan = self.checked_plan(sheet, job, &rows)?;
        let writes = self.block_writes(sheet, job, &rows, &plan)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        self.write_blocks(sheet, &writes)?;
        Ok(SplitDone {
            plan,
            changed: writes.iter().map(BlockWrite::range).collect(),
        })
    }

    fn checked_plan(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        rows: &SourceRows,
    ) -> Result<SplitPlan, EngineError> {
        let source = rows.source;
        let destination = job.destination;
        let widest = u16::try_from(rows.widest).map_err(|_| SplitRefusal::PastLastColumn)?;
        if u32::from(destination.col.get()) + u32::from(widest) > u32::from(MAX_COLS) {
            return Err(SplitRefusal::PastLastColumn.into());
        }
        if u64::from(destination.row.get()) + u64::from(source.rows()) > u64::from(MAX_ROWS) {
            return Err(SplitRefusal::PastLastRow.into());
        }
        let block = Range::new(
            destination,
            CellPos::new(
                destination.row.offset(i64::from(source.rows()) - 1),
                destination.col.offset(i64::from(widest) - 1),
            ),
        );
        let runs = column_runs(job, rows.widest);
        if runs.is_empty() {
            return Err(SplitRefusal::EverySkipped.into());
        }
        let written: Vec<Range> = runs
            .iter()
            .map(|(first, count)| {
                Range::new(
                    CellPos::new(block.start.row, block.start.col.offset(*first as i64)),
                    CellPos::new(
                        block.end.row,
                        block.start.col.offset((*first + *count) as i64 - 1),
                    ),
                )
            })
            .collect();
        let in_place = destination == source.start;
        if !in_place && written.iter().any(|area| area.intersects(&source)) {
            return Err(SplitRefusal::Overlap.into());
        }
        if let Some(merged) = self
            .merged(sheet)
            .into_iter()
            .find(|merged| written.iter().any(|area| merged.intersects(area)))
        {
            return Err(SplitRefusal::Merged(merged).into());
        }
        if let Some(array) = self.array_within(sheet, &written)? {
            return Err(SplitRefusal::Array(array).into());
        }
        if !self.skipped_rows(sheet, source)?.is_empty()
            || !self.skipped_rows(sheet, block)?.is_empty()
        {
            return Err(SplitRefusal::Filtered.into());
        }
        let written_columns: usize = runs.iter().map(|(_, count)| count).sum();
        let cells = (rows.rows.len() as u64).saturating_mul(written_columns as u64);
        if !within_budget(cells, rows.text_bytes) {
            return Err(SplitRefusal::TooLarge.into());
        }
        let converts_source = in_place && job.format(0) != ColumnFormat::Skip;
        let formulas = if converts_source {
            rows.rows.iter().filter(|row| row.formula).count() as u64
        } else {
            0
        };
        Ok(SplitPlan {
            source,
            rows: u32::try_from(rows.rows.len()).unwrap_or(u32::MAX),
            widest,
            block,
            overwritten: self.overwritten(sheet, job, rows, block, converts_source)?,
            formulas,
        })
    }

    // An array formula, or a cell it spills into, among `areas`: as Remove Duplicates does, the
    // array is refused whole rather than changed in part.
    fn array_within(&self, sheet: SheetId, areas: &[Range]) -> Result<Option<Range>, EngineError> {
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        let mut found = None;
        for area in areas {
            for_each_within(sheet_data, *area, |row, col, cell| {
                let anchor = match cell {
                    Cell::ArrayFormula(_) => Some((row, col)),
                    Cell::SpillCell(spill) => Some(spill.a),
                    _ => None,
                };
                let array = anchor.and_then(|(row, col)| match sheet_data.get(row, col) {
                    Some(Cell::ArrayFormula(array)) => Some((row, col, array.r)),
                    _ => None,
                });
                if let (None, Some((row, col, (width, height)))) = (found, array) {
                    found = Some(Range::new(
                        position(row, col),
                        position(row + height - 1, col + width - 1),
                    ));
                }
            });
        }
        Ok(found)
    }

    fn overwritten(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        rows: &SourceRows,
        block: Range,
        converts_source: bool,
    ) -> Result<u64, EngineError> {
        let source_start = rows.source.start.row;
        let mut written_rows = vec![false; rows.source.rows() as usize];
        for row in &rows.rows {
            if let Ok(offset) = usize::try_from(offset_of(row.row, source_start)) {
                written_rows[offset] = true;
            }
        }
        let first_row = row_i32(block.start.row);
        let first_col = col_i32(block.start.col);
        let mut count = 0;
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        for_each_within(sheet_data, block, |row, col, cell| {
            let (row_offset, piece) = ((row - first_row) as usize, (col - first_col) as usize);
            let replaces_source = converts_source && piece == 0;
            if written_rows.get(row_offset).copied().unwrap_or(false)
                && job.format(piece) != ColumnFormat::Skip
                && !replaces_source
                && !matches!(cell, Cell::EmptyCell { .. })
            {
                count += 1;
            }
        });
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_pieces_cut_the_written_columns_into_runs() {
        let mut job = TextToColumns::new(Range::single(CellPos::default()));
        job.formats = vec![
            ColumnFormat::General,
            ColumnFormat::Skip,
            ColumnFormat::Text,
            ColumnFormat::General,
            ColumnFormat::Skip,
        ];
        assert_eq!(column_runs(&job, 7), [(0, 1), (2, 2), (5, 2)]);
        assert_eq!(column_runs(&job, 2), [(0, 1)]);
    }
}
