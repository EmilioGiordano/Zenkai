// Text to Columns, previewing: the top of the column split as the wizard stands, and the check
// made before the wizard opens.

use std::ops::ControlFlow;

use ironcalc::base::types::{Cell, CellType};
use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{position, walk_within};
use crate::text_split::split_line;
use crate::text_to_columns::{SplitRefusal, TextToColumns};
use crate::workbook::{Engine, Workbook, rejected};

// `pieces` is empty when the cell is not text and so is left as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    pub text: String,
    pub is_text: bool,
    pub pieces: Vec<String>,
}

impl Workbook {
    // The first `max_rows` rows of the selection, without the blank ones; no row below them
    // is read.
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
        if max_rows == 0 {
            return Ok(Vec::new());
        }
        let last = u32::try_from(max_rows)
            .unwrap_or(u32::MAX)
            .min(source.rows())
            - 1;
        let top = Range::new(
            source.start,
            CellPos::new(source.start.row.offset(i64::from(last)), source.end.col),
        );
        let mut cells: Vec<(CellPos, CellType)> = Vec::new();
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        walk_within(sheet_data, top, true, |row, col, cell| {
            if !matches!(cell, Cell::EmptyCell { .. }) {
                cells.push((position(row, col), cell.get_type()));
            }
            ControlFlow::Continue(())
        });
        let mut rows = Vec::with_capacity(cells.len());
        for (pos, kind) in cells {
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

    // Rows hidden by hand count only inside a filter that hides rows, as for any edit.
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
}
