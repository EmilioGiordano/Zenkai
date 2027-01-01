use std::sync::atomic::AtomicBool;

use serde_json::Value;
use zenkai_types::{Range, SheetId};

use crate::blank_formats::BlankFormats;
use crate::error::EngineError;
use crate::text_source::unless_cancelled;
use crate::workbook::{Copied, Engine, Workbook, col_i32, is_whole_lines, rejected, row_i32};

impl Workbook {
    // Raising `cancel` ends the copy with `Cancelled` before its next row, so an edit that
    // waits for the workbook does not wait for a copy nobody will use.
    pub fn copy_unless_cancelled(
        &self,
        sheet: SheetId,
        range: Range,
        cancel: &AtomicBool,
    ) -> Result<Copied, EngineError> {
        // The cached end equals IronCalc's dimension, so copying each visible block of a
        // filter walks the sheet at most once instead of once per block.
        let end = self.used_end(sheet);
        let corners = [
            row_i32(range.start.row),
            col_i32(range.start.col),
            row_i32(range.end.row),
            col_i32(range.end.col),
        ];
        let copied = tracing::info_span!("copy_clipboard").in_scope(|| {
            self.model.copy_range_to_clipboard(
                sheet.0,
                corners,
                row_i32(end.row),
                col_i32(end.col),
                || unless_cancelled(cancel).map_err(|error| error.to_string()),
            )
        });
        unless_cancelled(cancel)?;
        let mut clipboard = copied.map_err(rejected)?;
        // Row by row, as this takes as long as reading the cells does.
        let rows = std::mem::take(&mut clipboard.data)
            .into_iter()
            .map(|(row, cells)| {
                unless_cancelled(cancel)?;
                let cells = serde_json::to_value(cells).map_err(|e| rejected(e.to_string()))?;
                Ok((row.to_string(), cells))
            })
            .collect::<Result<serde_json::Map<String, Value>, EngineError>>()?;
        let mut payload = serde_json::to_value(&clipboard).map_err(|e| rejected(e.to_string()))?;
        payload["data"] = Value::Object(rows);
        let text = payload
            .get("csv")
            .and_then(Value::as_str)
            .ok_or_else(|| rejected("clipboard payload lacks csv".to_string()))?
            .to_string();
        unless_cancelled(cancel)?;
        let held = range.clip_to(end).is_some_and(|held| held == range);
        let blank_formats = if held || is_whole_lines(range) {
            None
        } else {
            let model = self.model.get_model();
            Some(BlankFormats::of(model, sheet, range)?)
        };
        Ok(Copied {
            text,
            payload,
            styled: self.range_has_style(sheet, range),
            range,
            blank_formats,
        })
    }
}
