use ironcalc::base::cell::CellValue;
use ironcalc::base::types::{CachedValue, Cell, FormulaValue, SpillValue};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::EngineError;
use crate::workbook::{MAX_FILL_CELLS, Workbook, col_i32, row_i32};

fn is_text(cell: &Cell) -> bool {
    let value = match cell {
        Cell::SharedString { .. } => return true,
        Cell::SpillCell(spill) => return matches!(spill.v, SpillValue::Text(_)),
        Cell::CellFormula { v, .. } => v,
        Cell::ArrayFormula(array) => &array.v,
        _ => return false,
    };
    match value {
        FormulaValue::Text(_) => true,
        FormulaValue::Cached(kept) | FormulaValue::Circular(kept) => {
            matches!(**kept, CachedValue::Text(_))
        }
        _ => false,
    }
}

impl Workbook {
    // What to enter in `target` for it to hold `text` and nothing else, whatever it reads as.
    pub fn input_for_text(&self, sheet: SheetId, target: CellPos, text: &str) -> String {
        self.model.get_model().input_for_text(
            sheet.0,
            row_i32(target.row),
            col_i32(target.col),
            text,
        )
    }

    // Whether the value of the cell is a text, typed or from a formula. An error is not one.
    pub fn holds_text(&self, sheet: SheetId, pos: CellPos) -> bool {
        self.model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .ok()
            .and_then(|worksheet| worksheet.cell(row_i32(pos.row), col_i32(pos.col)))
            .is_some_and(is_text)
    }

    // The text a cell holds, when it has no formula of its own.
    pub fn constant_text(&self, sheet: SheetId, pos: CellPos) -> Option<String> {
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let model = self.model.get_model();
        let cell = model.workbook.worksheet(sheet.0).ok()?.cell(row, col)?;
        if !matches!(cell, Cell::SharedString { .. } | Cell::SpillCell(_)) || !is_text(cell) {
            return None;
        }
        match model.get_cell_value_by_index(sheet.0, row, col) {
            Ok(CellValue::String(text)) if !text.is_empty() => Some(text),
            _ => None,
        }
    }

    // `fill_with` for a text that must stay one.
    pub fn fill_with_text(
        &mut self,
        sheet: SheetId,
        text: &str,
        range: Range,
    ) -> Result<(), EngineError> {
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        let rows: Vec<Vec<String>> = (range.start.row.get()..=range.end.row.get())
            .map(|row| {
                (range.start.col.get()..=range.end.col.get())
                    .map(|col| {
                        let target =
                            CellPos::new(RowIdx::clamped(row.into()), ColIdx::clamped(col.into()));
                        self.input_for_text(sheet, target, text)
                    })
                    .collect()
            })
            .collect();
        let skipped = self.skipped_rows(sheet, range)?;
        self.fill_rows(sheet, range, &rows, &skipped)
    }
}
