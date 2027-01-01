// Which rows of the range asked for a sort reads and writes.

use std::collections::HashSet;

use zenkai_types::{Range, RowIdx, SheetId};

use crate::auto_filter::slice_in;
use crate::error::EngineError;
use crate::model::position;
use crate::workbook::{Workbook, row_i32};

impl Workbook {
    // The rows of `range` that show, and the hidden ones, 0-based. As in Excel, only the first
    // ones are sorted: a hidden row stays in place, whether a filter or the user hid it.
    pub(crate) fn shown_and_hidden_rows(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<(Vec<RowIdx>, HashSet<u32>), EngineError> {
        let rows = row_i32(range.start.row)..=row_i32(range.end.row);
        self.model.with_hidden_rows(sheet, |hidden| {
            let hidden = slice_in(hidden, rows.clone());
            let shown = rows
                .filter(|row| hidden.binary_search(row).is_err())
                .map(|row| position(row, 1).row)
                .collect();
            let hidden = hidden
                .iter()
                .filter_map(|row| u32::try_from(*row - 1).ok())
                .collect();
            (shown, hidden)
        })
    }
}
