// Which rows of the range asked for a sort reads and writes.

use std::collections::HashSet;

use zenkai_types::{Range, RowIdx, SheetId};

use crate::auto_filter::{slice_in, worksheet};
use crate::error::EngineError;
use crate::model::position;
use crate::workbook::{Workbook, row_i32, row_pixels};

impl Workbook {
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
}
