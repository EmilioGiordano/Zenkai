// Text to Columns, writing: the inputs of every written rectangle, worked out and checked
// before the first one is written.

use std::sync::atomic::AtomicBool;

use ironcalc::base::number_format::get_num_fmt_str;
use ironcalc::base::types::Worksheet;
use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::filtered_clear::row_styles;
use crate::text_convert::{TargetFormat, cell_input};
use crate::text_source::{SourceRows, offset_of, unless_cancelled};
use crate::text_to_columns::{SplitPlan, TextToColumns, kept_pieces};
use crate::workbook::{Engine, Workbook, check_input, col_i32, row_i32};

pub(crate) struct BlockWrite {
    origin: CellPos,
    rows: Vec<Vec<String>>,
}

impl BlockWrite {
    pub(crate) fn range(&self) -> Range {
        let height = i64::try_from(self.rows.len()).unwrap_or(i64::MAX);
        let width = self.rows.first().map_or(0, Vec::len);
        let width = i64::try_from(width).unwrap_or(i64::MAX);
        Range::new(
            self.origin,
            CellPos::new(
                self.origin.row.offset(height - 1),
                self.origin.col.offset(width - 1),
            ),
        )
    }
}

impl Workbook {
    pub(crate) fn block_writes(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        rows: &SourceRows,
        plan: &SplitPlan,
        cancel: &AtomicBool,
    ) -> Result<Vec<BlockWrite>, EngineError> {
        let ws = worksheet(self.model.get_model(), sheet)?;
        let targets = TargetFormats::of(self, ws, plan.block);
        let spaces = job.split.spaces();
        let kept = kept_pieces(job, rows.widest);
        let mut writes = Vec::new();
        for row_run in rows.rows.chunk_by(|a, b| b.row.get() == a.row.get() + 1) {
            let row_offset = offset_of(row_run[0].row, rows.source.start.row);
            let origin = CellPos::new(
                plan.block.start.row.offset(row_offset),
                plan.block.start.col,
            );
            let inputs = row_run
                .iter()
                .enumerate()
                .map(|(index, source_row)| {
                    unless_cancelled(cancel)?;
                    let row = origin.row.offset(index as i64);
                    Ok(kept
                        .iter()
                        .enumerate()
                        .filter_map(|(packed, piece)| {
                            let text = source_row.pieces.get(*piece).map_or("", String::as_str);
                            let col = plan.block.start.col.offset(packed as i64);
                            let target = targets.at(ws, CellPos::new(row, col));
                            cell_input(text, job.format(*piece), job.marks, spaces, target)
                        })
                        .collect())
                })
                .collect::<Result<Vec<Vec<String>>, EngineError>>()?;
            writes.push(BlockWrite {
                origin,
                rows: inputs,
            });
        }
        unless_cancelled(cancel)?;
        Ok(writes)
    }

    // Every input is checked before the first rectangle is written, and a rectangle the
    // engine still refuses takes back those written before it, so a failure leaves the sheet
    // as it was.
    pub(crate) fn write_blocks(
        &mut self,
        sheet: SheetId,
        writes: &[BlockWrite],
    ) -> Result<(), EngineError> {
        writes
            .iter()
            .flat_map(|write| write.rows.iter().flatten())
            .try_for_each(|input| check_input(input))?;
        let mut written = 0;
        let result = self.as_one_undo_step(|book| {
            // The step evaluates once when it ends, not once per rectangle.
            book.model.pause_evaluation();
            writes.iter().try_for_each(|write| {
                book.set_inputs(sheet, write.origin, &write.rows)?;
                written += 1;
                Ok(())
            })
        });
        if result.is_err() && written > 0 {
            self.undo()?;
        }
        result
    }
}

// Which cells of the block are formatted as Text, read as `Worksheet::get_style` does but
// with the row and column styles looked up once, not once per cell.
struct TargetFormats {
    text_styles: Vec<bool>,
    row_styles: std::collections::HashMap<i32, Option<i32>>,
    first_col: i32,
    column_styles: Vec<i32>,
}

impl TargetFormats {
    fn of(book: &Workbook, ws: &Worksheet, block: Range) -> TargetFormats {
        let styles = &book.model.get_model().workbook.styles;
        let text_styles = styles
            .cell_xfs
            .iter()
            .map(|xf| get_num_fmt_str(xf.num_fmt_id, &styles.num_fmts) == "@")
            .collect();
        let first_col = col_i32(block.start.col);
        let column_styles = (first_col..=col_i32(block.end.col))
            .map(|col| {
                ws.cols
                    .iter()
                    .find(|range| (range.min..=range.max).contains(&col))
                    .and_then(|range| range.style)
                    .unwrap_or(0)
            })
            .collect();
        TargetFormats {
            text_styles,
            row_styles: row_styles(ws),
            first_col,
            column_styles,
        }
    }

    fn at(&self, ws: &Worksheet, pos: CellPos) -> TargetFormat {
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let style = match ws.sheet_data.get(row, col) {
            Some(cell) => cell.get_style(),
            None => match self.row_styles.get(&row) {
                Some(Some(style)) => *style,
                _ => self
                    .column_styles
                    .get((col - self.first_col) as usize)
                    .copied()
                    .unwrap_or(0),
            },
        };
        let text = usize::try_from(style)
            .ok()
            .and_then(|index| self.text_styles.get(index))
            .copied()
            .unwrap_or(false);
        if text {
            TargetFormat::Text
        } else {
            TargetFormat::Other
        }
    }
}
