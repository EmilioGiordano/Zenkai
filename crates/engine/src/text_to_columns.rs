// Excel's Convert Text to Columns on one column of a sheet: only text cells are split and
// converted, then written as static values into the block from the destination rightwards,
// packed when columns are skipped, as one undo step. Rows whose source cell shows nothing
// are left alone, as are numbers, dates, booleans and errors.

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use ironcalc::base::types::{Cell, CellType};
use zenkai_types::{CellPos, GoToTarget, MAX_COLS, MAX_ROWS, Range, SheetId, parse_go_to};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{for_each_within, position, walk_within};
use crate::rectangles::covering_rectangles;
use crate::text_convert::{
    ColumnFormat, Converted, NumberMarks, general_becomes_date, general_number_reworded,
    leading_zero_loss, many_digits,
};
use crate::text_source::{SourceRows, offset_of, unless_cancelled, within_budget};
use crate::text_split::{Split, split_line};
use crate::text_write::BlockWrite;
use crate::workbook::{Engine, Workbook, col_i32, rejected, row_i32};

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
    // Source rows that hold text and are converted.
    pub rows: u32,
    // Kept columns written, packed from the destination.
    pub widest: u16,
    // From the destination, as many rows as the source and `widest` packed columns.
    pub block: Range,
    // Cells with contents, other than the source's own, that the conversion replaces or empties.
    pub overwritten: u64,
    // How the overwritten cells group, for the warning: their count, bounding range and first.
    pub overwrite_areas: u64,
    pub overwrite_bound: Option<Range>,
    pub overwrite_first: Option<Range>,
    // Source formulas that become the values they show.
    pub formulas: u64,
    // Source cells that hold a number, date, boolean or error and are left as they are.
    // Blank cells are never counted.
    pub not_text: u64,
    // Values General would change, each counted separately for the warning.
    pub general_zeros: u64,
    pub general_digits: u64,
    pub general_changed: u64,
    pub general_dates: u64,
    // Date pieces that do not fit their order and stay text.
    pub date_unparsed: u64,
    // The selection runs past row 100 of the preview and holds more fields there.
    pub wide_rows: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitDone {
    pub plan: SplitPlan,
    // The rectangles written, which skipped columns and rows left alone separate.
    pub changed: Vec<Range>,
}

// One previewed source row: the text it shows, whether it is a text cell that splits,
// and the pieces the wizard's current split cuts it into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    pub text: String,
    pub is_text: bool,
    pub pieces: Vec<String>,
}

// Kept pieces, packed from the destination, as original piece indices.
pub(crate) fn kept_pieces(job: &TextToColumns, widest: usize) -> Vec<usize> {
    (0..widest)
        .filter(|piece| job.format(*piece) != ColumnFormat::Skip)
        .collect()
}

// `written` goes down the sheet without overlapping, and every area has the same columns, so
// a merge can only meet the first area that ends at or past its top row.
fn first_merge_in(merges: Vec<Range>, written: &[Range]) -> Option<Range> {
    merges.into_iter().find(|merge| {
        let below = written.partition_point(|area| area.end.row < merge.start.row);
        written
            .get(below)
            .is_some_and(|area| merge.intersects(area))
    })
}

fn bounding_of(areas: &[Range]) -> Option<Range> {
    let mut bound: Option<Range> = None;
    for area in areas {
        bound = Some(match bound {
            None => *area,
            Some(current) => Range::new(
                CellPos::new(
                    current.start.row.min(area.start.row),
                    current.start.col.min(area.start.col),
                ),
                CellPos::new(
                    current.end.row.max(area.end.row),
                    current.end.col.max(area.end.col),
                ),
            ),
        });
    }
    bound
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

    // The first `max_rows` non-blank source rows, split with the wizard's current split,
    // for the step previews. Cells that hold a number, date, boolean or error keep
    // `is_text` false so the preview marks them left as they are; blank cells are skipped.
    pub fn text_to_columns_preview(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        max_rows: usize,
    ) -> Result<Vec<PreviewRow>, EngineError> {
        if job.source.cols() != 1 {
            return Err(SplitRefusal::SeveralColumns.into());
        }
        let source = job
            .source
            .clip_to(self.used_end(sheet))
            .ok_or(SplitRefusal::Nothing)?;
        let mut cells: Vec<(i32, CellType)> = Vec::new();
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        for_each_within(sheet_data, source, |row, _, cell| {
            if !matches!(cell, Cell::EmptyCell { .. }) {
                cells.push((row, cell.get_type()));
            }
        });
        cells.sort_unstable_by_key(|(row, _)| *row);
        cells.truncate(max_rows);
        let mut rows = Vec::with_capacity(cells.len());
        for (row, kind) in cells {
            let pos = position(row, col_i32(source.start.col));
            let text = self
                .formatted_text(sheet, pos)
                .ok_or_else(|| rejected(format!("cell {pos} could not be read")))?;
            if text.is_empty() {
                continue;
            }
            let is_text = kind == CellType::Text;
            let pieces = if is_text {
                split_line(&text, &job.split).map_err(|_| SplitRefusal::PastLastColumn)?
            } else {
                Vec::new()
            };
            rows.push(PreviewRow {
                text,
                is_text,
                pieces,
            });
        }
        Ok(rows)
    }

    // Whether a filter hides rows in the selection, or rows were hidden by hand: the
    // wizard refuses before it opens, so every row converts.
    pub fn text_to_columns_filtered(
        &self,
        sheet: SheetId,
        source: Range,
    ) -> Result<bool, EngineError> {
        let Some(source) = source.clip_to(self.used_end(sheet)) else {
            return Ok(false);
        };
        Ok(!self.skipped_rows(sheet, source)?.is_empty())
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
        self.checked_plan(sheet, job, &rows, cancel)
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
        let plan = self.checked_plan(sheet, job, &rows, cancel)?;
        let writes = self.block_writes(sheet, job, &rows, &plan, cancel)?;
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
        cancel: &AtomicBool,
    ) -> Result<SplitPlan, EngineError> {
        let source = rows.source;
        let destination = job.destination;
        let kept = kept_pieces(job, rows.widest);
        if kept.is_empty() {
            return Err(SplitRefusal::EverySkipped.into());
        }
        let packed = kept.len();
        let widest = u16::try_from(packed).map_err(|_| SplitRefusal::PastLastColumn)?;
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
        let mut written: Vec<Range> = Vec::new();
        for row_run in rows.rows.chunk_by(|a, b| b.row.get() == a.row.get() + 1) {
            let row_offset = offset_of(row_run[0].row, rows.source.start.row);
            let origin = CellPos::new(block.start.row.offset(row_offset), block.start.col);
            written.push(Range::new(
                origin,
                CellPos::new(
                    origin.row.offset(row_run.len() as i64 - 1),
                    origin.col.offset(packed as i64 - 1),
                ),
            ));
        }
        let in_place = destination == source.start;
        if !in_place && written.iter().any(|area| area.intersects(&source)) {
            return Err(SplitRefusal::Overlap.into());
        }
        unless_cancelled(cancel)?;
        if let Some(merged) = first_merge_in(self.merged(sheet), &written) {
            return Err(SplitRefusal::Merged(merged).into());
        }
        if let Some(array) = self.array_within(sheet, &written, cancel)? {
            return Err(SplitRefusal::Array(array).into());
        }
        if !self.skipped_rows(sheet, source)?.is_empty()
            || !self.skipped_rows(sheet, block)?.is_empty()
        {
            return Err(SplitRefusal::Filtered.into());
        }
        let cells = (rows.rows.len() as u64).saturating_mul(packed as u64);
        if !within_budget(cells, rows.text_bytes) {
            return Err(SplitRefusal::TooLarge.into());
        }
        let formulas = if in_place {
            rows.rows.iter().filter(|row| row.formula).count() as u64
        } else {
            0
        };
        let (overwritten, cells_hit) =
            self.overwritten_cells(sheet, job, rows, block, &kept, cancel)?;
        let areas = covering_rectangles(cells_hit);
        let overwrite_areas = areas.len() as u64;
        let overwrite_first = areas.first().copied();
        let overwrite_bound = bounding_of(&areas);
        let counts = self.general_counts(job, rows, &kept, cancel)?;
        let wide_rows = source.rows() > 100 && rows.widest > rows.preview_widest;
        Ok(SplitPlan {
            source,
            rows: u32::try_from(rows.rows.len()).unwrap_or(u32::MAX),
            widest,
            block,
            overwritten,
            overwrite_areas,
            overwrite_bound,
            overwrite_first,
            formulas,
            not_text: rows.not_text,
            general_zeros: counts.0,
            general_digits: counts.1,
            general_changed: counts.2,
            general_dates: counts.3,
            date_unparsed: counts.4,
            wide_rows,
        })
    }

    fn general_counts(
        &self,
        job: &TextToColumns,
        rows: &SourceRows,
        kept: &[usize],
        cancel: &AtomicBool,
    ) -> Result<(u64, u64, u64, u64, u64), EngineError> {
        let spaces = job.split.spaces();
        let mut zeros = 0;
        let mut digits = 0;
        let mut changed = 0;
        let mut dates = 0;
        let mut unparsed = 0;
        for row in &rows.rows {
            unless_cancelled(cancel)?;
            for piece in kept {
                let format = job.format(*piece);
                if format == ColumnFormat::Skip {
                    continue;
                }
                let text = row.pieces.get(*piece).map_or("", String::as_str);
                if text.is_empty() {
                    continue;
                }
                match format {
                    ColumnFormat::General => {
                        if leading_zero_loss(text, job.marks) {
                            zeros += 1;
                        }
                        if many_digits(text, job.marks) {
                            digits += 1;
                        }
                        if general_becomes_date(text, job.marks) {
                            dates += 1;
                        } else if general_number_reworded(text, job.marks) {
                            changed += 1;
                        }
                    }
                    ColumnFormat::Date(_) => {
                        if crate::text_convert::convert(text, format, job.marks, spaces)
                            .is_some_and(|converted| matches!(converted, Converted::Text(_)))
                        {
                            unparsed += 1;
                        }
                    }
                    ColumnFormat::Text | ColumnFormat::Skip => {}
                }
            }
        }
        Ok((zeros, digits, changed, dates, unparsed))
    }

    // An array formula, or a cell it spills into, among `areas`: as Remove Duplicates does, the
    // array is refused whole rather than changed in part.
    fn array_within(
        &self,
        sheet: SheetId,
        areas: &[Range],
        cancel: &AtomicBool,
    ) -> Result<Option<Range>, EngineError> {
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        let mut found = None;
        for area in areas {
            unless_cancelled(cancel)?;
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
                        position(
                            row.saturating_add(height).saturating_sub(1),
                            col.saturating_add(width).saturating_sub(1),
                        ),
                    ));
                }
            });
        }
        Ok(found)
    }

    fn overwritten_cells(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        rows: &SourceRows,
        block: Range,
        kept: &[usize],
        cancel: &AtomicBool,
    ) -> Result<(u64, Vec<CellPos>), EngineError> {
        let source_start = rows.source.start.row;
        let mut written_rows = vec![false; rows.source.rows() as usize];
        for row in &rows.rows {
            if let Ok(offset) = usize::try_from(offset_of(row.row, source_start)) {
                written_rows[offset] = true;
            }
        }
        let in_place = job.destination == rows.source.start;
        let first_row = row_i32(block.start.row);
        let first_col = col_i32(block.start.col);
        let mut cells_hit = Vec::new();
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        walk_within(sheet_data, block, false, |row, col, cell| {
            if cancel.load(Ordering::Relaxed) {
                return ControlFlow::Break(());
            }
            let row_offset = (row - first_row) as usize;
            let packed = (col - first_col) as usize;
            let replaces_source = in_place && packed == 0;
            if written_rows.get(row_offset).copied().unwrap_or(false)
                && !replaces_source
                && !matches!(cell, Cell::EmptyCell { .. })
            {
                cells_hit.push(position(row, col));
            }
            ControlFlow::Continue(())
        });
        unless_cancelled(cancel)?;
        let count = cells_hit.len() as u64;
        Ok((count, cells_hit))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_merge_is_found_among_separate_written_rows() {
        let range = |a1: &str| Range::parse_a1(a1).unwrap();
        let written = [range("B2:C2"), range("B4:C6"), range("B9:C9")];
        for (merge, meets) in [
            ("A1:D1", false),
            ("C1:D2", true),
            ("B3:C3", false),
            ("C6:C8", true),
            ("B7:C8", false),
            ("D4:E6", false),
            ("A1:B20", true),
            ("A10:D12", false),
        ] {
            let found = first_merge_in(vec![range(merge)], &written);
            assert_eq!(found, meets.then(|| range(merge)), "{merge}");
        }
    }

    #[test]
    fn a_cancel_after_the_rows_are_read_stops_the_plan_and_the_inputs() {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        let source = Range::single(CellPos::default());
        book.set_input(sheet, source.start, "a\tb").unwrap();
        let job = TextToColumns::new(source);
        let (going, stopped) = (AtomicBool::new(false), AtomicBool::new(true));
        let rows = book
            .split_source(sheet, &job, &going, &AtomicU32::new(0))
            .unwrap();
        assert!(matches!(
            book.checked_plan(sheet, &job, &rows, &stopped),
            Err(EngineError::Cancelled)
        ));
        let plan = book.checked_plan(sheet, &job, &rows, &going).unwrap();
        assert!(matches!(
            book.block_writes(sheet, &job, &rows, &plan, &stopped),
            Err(EngineError::Cancelled)
        ));
    }

    #[test]
    fn skipped_columns_pack_from_the_destination() {
        let mut job = TextToColumns::new(Range::single(CellPos::default()));
        job.formats = vec![
            ColumnFormat::Skip,
            ColumnFormat::General,
            ColumnFormat::Skip,
            ColumnFormat::Text,
        ];
        assert_eq!(kept_pieces(&job, 3), vec![1]);
        assert_eq!(kept_pieces(&job, 4), vec![1, 3]);
        assert_eq!(kept_pieces(&job, 5), vec![1, 3, 4]);
        assert!(kept_pieces(&job, 1).is_empty());
    }
}
