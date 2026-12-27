use ironcalc::base::types::Col;
use zenkai_types::{ColIdx, Range, RowIdx, SheetId};

use crate::column_units;
use crate::error::EngineError;
use crate::workbook::{COLUMN_WIDTH_FACTOR, Workbook, col_i32, rejected};

impl Workbook {
    // IronCalc gives a column its own fixed width when a format makes the first entry of it.
    // Excel draws the width of an entry even with customWidth="0", so the new ones take the
    // default of the sheet, in the step of the format. An entry the file has at that fixed
    // width says it, and stays.
    pub(crate) fn sizing_new_columns<T>(
        &mut self,
        sheet: SheetId,
        range: Range,
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        if range.start.row != RowIdx::default() || range.end.row != RowIdx::LAST {
            return edit(self);
        }
        let had_entry = self.columns_where(sheet, |_| true)?;
        let edited = edit(self)?;
        let at_fixed_width = self.columns_where(sheet, Col::has_default_width)?;
        let worksheet = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(rejected)?;
        let width = self.stored_default_width(worksheet) * COLUMN_WIDTH_FACTOR;
        let mut runs: Vec<(i32, i32, f64)> = Vec::new();
        for (column, (had, fixed)) in (1..).zip(had_entry.iter().zip(&at_fixed_width)) {
            if *had || !*fixed {
                continue;
            }
            match runs.last_mut() {
                Some((_, last, _)) if *last + 1 == column => *last = column,
                _ => runs.push((column, column, width)),
            }
        }
        if !runs.is_empty() {
            self.model
                .edit_keeping_cells(|model| model.set_widths_in_newest_step(sheet.0, &runs))
                .map_err(rejected)?;
        }
        Ok(edited)
    }

    // One flag for each column of the sheet, by the entry that decides it.
    fn columns_where(
        &self,
        sheet: SheetId,
        is: impl Fn(&Col) -> bool,
    ) -> Result<Vec<bool>, EngineError> {
        let last_column = col_i32(ColIdx::LAST);
        let worksheet = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(rejected)?;
        let entries = worksheet
            .cols
            .iter()
            .filter(|col| col.min <= last_column)
            .map(|col| (col.min.max(1), col.max.min(last_column), is(col)));
        let mut flags = vec![false; usize::from(zenkai_types::MAX_COLS)];
        for (first, last, flag) in column_units::first_wins(entries) {
            flags[first as usize - 1..last as usize].fill(flag);
        }
        Ok(flags)
    }
}
