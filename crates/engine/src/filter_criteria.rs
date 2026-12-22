// Tests the rows of an AutoFilter against its criteria, which match the text each cell shows
// ignoring case.

use std::collections::{HashMap, HashSet};

use ironcalc::base::Model;
use ironcalc::base::cell_store::CellStore;
use ironcalc::base::types::{AutoFilter, Cell, FilterCriteria};
use zenkai_types::SheetId;

use crate::shown_cells::UNREADABLE_CELL;

fn shown_text(model: &Model, sheet: SheetId, row: i32, column: i32) -> String {
    match model.get_formatted_cell_value(sheet.0, row, column) {
        Ok(text) => text,
        Err(error) => {
            tracing::warn!(%error, row, column, "could not read cell");
            UNREADABLE_CELL.to_string()
        }
    }
}

// Which of a filter's criteria a test of its rows reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CriteriaRead {
    All,
    // Every column but this offset, as the column's own list shows.
    AllBut(i32),
    // Only the lists of values, which the engine evaluates.
    Values,
}

// The criteria of a filter's columns, ready to test rows against. The rules kept from the
// file hide the filter's kept rows, whichever of them hid each one.
pub(crate) struct RowCriteria<'a> {
    non_blank: Vec<(i32, HashSet<String>)>,
    allowing_blank: HashMap<i32, HashSet<String>>,
    kept_rows: &'a [i32],
}

impl<'a> RowCriteria<'a> {
    pub(crate) fn of(filter: &'a AutoFilter, read: CriteriaRead) -> RowCriteria<'a> {
        let mut criteria = RowCriteria {
            non_blank: Vec::new(),
            allowing_blank: HashMap::new(),
            kept_rows: &[],
        };
        for column in &filter.columns {
            if read == CriteriaRead::AllBut(column.column) {
                continue;
            }
            match &column.criteria {
                FilterCriteria::None => {}
                FilterCriteria::Values { values, blank } => {
                    let col = filter.first_column + column.column;
                    let lowered: HashSet<String> =
                        values.iter().map(|v| v.to_lowercase()).collect();
                    if *blank {
                        criteria.allowing_blank.insert(col, lowered);
                    } else {
                        criteria.non_blank.push((col, lowered));
                    }
                }
                FilterCriteria::Kept(_) if read != CriteriaRead::Values => {
                    criteria.kept_rows = &filter.kept_rows;
                }
                FilterCriteria::Kept(_) => {}
            }
        }
        criteria
    }

    // Empty cells pass a blank-allowing list without a read and fail any other list, so
    // work per row follows the cells present in the row rather than the filter's width.
    pub(crate) fn passes(
        &self,
        model: &Model,
        sheet_data: &CellStore,
        sheet: SheetId,
        row: i32,
    ) -> bool {
        if self.kept_rows.binary_search(&row).is_ok() {
            return false;
        }
        let row_len = sheet_data.row_len(row);
        if row_len < self.non_blank.len() {
            return false;
        }
        for (column, values) in &self.non_blank {
            if matches!(
                sheet_data.get(row, *column),
                None | Some(Cell::EmptyCell { .. })
            ) {
                return false;
            }
            let text = shown_text(model, sheet, row, *column).to_lowercase();
            if text.is_empty() || !values.contains(&text) {
                return false;
            }
        }
        if self.allowing_blank.is_empty() || row_len == 0 {
            return true;
        }
        if row_len <= self.allowing_blank.len() {
            for (column, cell) in sheet_data.row_cells(row) {
                if matches!(cell, Cell::EmptyCell { .. }) {
                    continue;
                }
                if let Some(values) = self.allowing_blank.get(&column) {
                    let text = shown_text(model, sheet, row, column).to_lowercase();
                    if !text.is_empty() && !values.contains(&text) {
                        return false;
                    }
                }
            }
        } else {
            for (&column, values) in &self.allowing_blank {
                if matches!(
                    sheet_data.get(row, column),
                    None | Some(Cell::EmptyCell { .. })
                ) {
                    continue;
                }
                let text = shown_text(model, sheet, row, column).to_lowercase();
                if !text.is_empty() && !values.contains(&text) {
                    return false;
                }
            }
        }
        true
    }
}
