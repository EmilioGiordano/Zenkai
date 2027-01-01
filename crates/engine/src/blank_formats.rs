use std::collections::HashMap;

use ironcalc::base::Model;
use ironcalc::base::types::Style;
use zenkai_types::{Range, SheetId};

use crate::error::EngineError;
use crate::paste_special::swap_borders;
use crate::workbook::{col_i32, rejected, row_i32};

// The formats that the blank cells of a copy show past the used area of its sheet, where only
// rows and columns have one. Read with the copy: a later paste can change where it came from.
#[derive(Clone, Debug)]
pub(crate) struct BlankFormats {
    styles: Vec<Style>,
    // Each run of columns with one format, by its first column. Both count from the corner of the
    // copy, and both hold positions in `styles`.
    columns: Vec<(i32, usize)>,
    rows: HashMap<i32, usize>,
}

impl BlankFormats {
    pub(crate) fn of(
        model: &Model<'_>,
        sheet: SheetId,
        range: Range,
    ) -> Result<BlankFormats, EngineError> {
        let worksheet = model
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let (first_row, last_row) = (row_i32(range.start.row), row_i32(range.end.row));
        let (first_col, last_col) = (col_i32(range.start.col), col_i32(range.end.col));
        let mut styles = Vec::new();
        let mut known: HashMap<i32, usize> = HashMap::new();
        let mut place = |index: i32, read: &dyn Fn() -> Result<Option<Style>, String>| {
            if let Some(place) = known.get(&index) {
                return Ok(*place);
            }
            styles.push(read().map_err(rejected)?.unwrap_or_default());
            known.insert(index, styles.len() - 1);
            Ok::<usize, EngineError>(styles.len() - 1)
        };
        let indexes = worksheet
            .column_styles(first_col, last_col)
            .map_err(rejected)?;
        let mut columns = Vec::new();
        let mut previous = None;
        for (across, index) in (0..).zip(indexes) {
            if previous != Some(index) {
                let read = || model.get_column_style(sheet.0, first_col + across);
                columns.push((across, place(index, &read)?));
                previous = Some(index);
            }
        }
        let mut rows = HashMap::new();
        for row in &worksheet.rows {
            let inside = (first_row..=last_row).contains(&row.r);
            if row.custom_format && inside && !rows.contains_key(&(row.r - first_row)) {
                let read = || model.get_row_style(sheet.0, row.r);
                rows.insert(row.r - first_row, place(row.s, &read)?);
            }
        }
        Ok(BlankFormats {
            styles,
            columns,
            rows,
        })
    }

    pub(crate) fn styles(&self, transposed: bool) -> Vec<Style> {
        let mut styles = self.styles.clone();
        if transposed {
            for style in &mut styles {
                swap_borders(&mut style.border);
            }
        }
        styles
    }

    // The position in `styles` of the format of the cell `down` rows and `across` columns from the
    // corner of the copy.
    pub(crate) fn at(&self, down: i32, across: i32) -> usize {
        self.rows.get(&down).copied().unwrap_or_else(|| {
            let run = self.columns.partition_point(|(first, _)| *first <= across);
            self.columns[run.saturating_sub(1)].1
        })
    }
}
