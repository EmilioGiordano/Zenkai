//! Merged ranges follow the rows and columns they cover.

use super::{Axis, LineChange, LineEdit};
use crate::expressions::utils;
use crate::types::Worksheet;

// The rows and the columns of a merged range, each first to last. `None` if it does not read
// as a range of cells.
fn merged_lines(merge: &str) -> Option<((i32, i32), (i32, i32))> {
    let upper = merge.to_uppercase();
    let (start, end) = upper.split_once(':').unwrap_or((&upper, &upper));
    let start = utils::parse_reference_a1(start)?;
    let end = utils::parse_reference_a1(end)?;
    Some((
        (start.row.min(end.row), start.row.max(end.row)),
        (start.column.min(end.column), start.column.max(end.column)),
    ))
}

impl LineEdit {
    // A merged range after the edit, `None` once one cell or less of it is left. One that does
    // not read as a range is kept as it is.
    fn merge(&self, merge: &str) -> Option<String> {
        let Some((rows, columns)) = merged_lines(merge) else {
            return Some(merge.to_string());
        };
        let (moved_rows, moved_columns) = match self.axis {
            Axis::Row => (self.span(rows.0, rows.1)?, columns),
            Axis::Column => (rows, self.span(columns.0, columns.1)?),
        };
        if (moved_rows, moved_columns) == (rows, columns) {
            return Some(merge.to_string());
        }
        if moved_rows.0 == moved_rows.1 && moved_columns.0 == moved_columns.1 {
            return None;
        }
        Some(format!(
            "{}{}:{}{}",
            utils::number_to_column(moved_columns.0)?,
            moved_rows.0,
            utils::number_to_column(moved_columns.1)?,
            moved_rows.1
        ))
    }

    fn merges(&self, merges: &[String]) -> Vec<String> {
        merges
            .iter()
            .filter_map(|merge| self.merge(merge))
            .collect()
    }
}

impl Worksheet {
    /// Refuses to move lines when that would tear a merged range apart, as Excel does.
    pub(super) fn check_merges_kept_whole(&self, edit: &LineEdit) -> Result<(), String> {
        if !matches!(edit.change, LineChange::Block { .. }) {
            return Ok(());
        }
        let torn = self.merge_cells.iter().any(|merge| {
            merged_lines(merge).is_some_and(|(rows, columns)| {
                let (first, last) = match edit.axis {
                    Axis::Row => rows,
                    Axis::Column => columns,
                };
                edit.splits(first, last)
            })
        });
        if torn {
            let lines = match edit.axis {
                Axis::Row => "rows",
                Axis::Column => "columns",
            };
            return Err(format!(
                "Cannot move {lines} because that would split a merged range"
            ));
        }
        Ok(())
    }

    /// Moves the merged ranges and returns them as they were, `None` when the opposite edit
    /// gives them back.
    pub(super) fn move_merges(&mut self, edit: &LineEdit) -> Option<Vec<String>> {
        if self.merge_cells.is_empty() {
            return None;
        }
        let moved = edit.merges(&self.merge_cells);
        let before = std::mem::replace(&mut self.merge_cells, moved);
        (edit.opposite().merges(&self.merge_cells) != before).then_some(before)
    }
}
