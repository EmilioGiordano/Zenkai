//! Inserted rows take the format of the row above and inserted columns that of the column on
//! their left, as in Excel. Only the format: no content, size or hidden state.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use super::{Axis, LineChange, LineEdit};
use crate::auto_filter::LineMove;
use crate::constants::{
    COLUMN_WIDTH_FACTOR, DEFAULT_COLUMN_WIDTH, DEFAULT_ROW_HEIGHT, LAST_ROW, ROW_HEIGHT_FACTOR,
};
use crate::model::Model;
use crate::types::{Cell, Col, Row, Styles, Workbook, Worksheet};

// The cells and row entries one insert may make: 16 columns beside one with a style of its own
// in every row. A cell takes 36 bytes, so they take about 600 MB.
const MAX_INHERITED: i64 = 16 * LAST_ROW as i64;

// A cell of the line the format comes from whose style is not the one of its row or column.
struct StyledCell {
    // Its place in the line.
    at: i32,
    style: i32,
    // What the new cells beside it show without one of their own.
    line_style: i32,
}

impl LineEdit {
    // The line the inserted ones take their format from, and the inserted ones.
    fn inheriting(&self) -> Option<(i32, RangeInclusive<i32>)> {
        let LineChange::Shift(LineMove::Insert { at, count }) = self.change else {
            return None;
        };
        let last = at.saturating_add(count).saturating_sub(1).min(self.limit());
        (at > 1 && at <= last).then_some((at - 1, at..=last))
    }
}

impl Worksheet {
    fn column_style_in_force(&self, column: i32) -> i32 {
        self.cols
            .iter()
            .find(|col| (col.min..=col.max).contains(&column))
            .and_then(|col| col.style)
            .unwrap_or(0)
    }

    fn styled_cells_of_row(&self, row: i32) -> impl Iterator<Item = StyledCell> + '_ {
        self.sheet_data
            .row_cells(row)
            .map(move |(column, cell)| StyledCell {
                at: column,
                style: cell.get_style(),
                line_style: self.get_row_column_style(row, column),
            })
            .filter(|cell| cell.style != cell.line_style)
    }

    fn styled_cells_of_column(&self, column: i32) -> impl Iterator<Item = StyledCell> + '_ {
        let column_style = self.column_style_in_force(column);
        let mut entries = self.row_entries_in_force(1, LAST_ROW).peekable();
        self.sheet_data
            .iter_between((1, column), (LAST_ROW, column))
            .map(move |(row, _, cell)| {
                while entries.next_if(|entry| entry.r < row).is_some() {}
                let line_style = entries
                    .peek()
                    .filter(|entry| entry.r == row && entry.custom_format)
                    .map_or(column_style, |entry| entry.s);
                StyledCell {
                    at: row,
                    style: cell.get_style(),
                    line_style,
                }
            })
            .filter(|cell| cell.style != cell.line_style)
    }

    fn inherit_row_format(
        &mut self,
        above: i32,
        rows: RangeInclusive<i32>,
        styles: &mut Styles,
    ) -> Result<(), String> {
        let cells: Vec<StyledCell> = self.styled_cells_of_row(above).collect();
        let cells = without_quote_prefix(cells, styles)?;
        if !cells.is_empty() {
            for row in rows.clone() {
                self.sheet_data
                    .insert_row(row, cells.iter().map(|cell| (cell.at, cell.empty())));
            }
        }
        let row_style = self
            .row_entry(above)
            .filter(|entry| entry.custom_format)
            .map(|entry| entry.s);
        if let Some(s) = row_style {
            self.insert_row_entries(
                rows.map(|r| Row {
                    r,
                    height: DEFAULT_ROW_HEIGHT / ROW_HEIGHT_FACTOR,
                    has_height: false,
                    custom_format: true,
                    custom_height: false,
                    s,
                    hidden: false,
                })
                .collect(),
            );
        }
        Ok(())
    }

    fn inherit_column_format(
        &mut self,
        left: i32,
        columns: RangeInclusive<i32>,
        styles: &mut Styles,
    ) -> Result<(), String> {
        let cells: Vec<StyledCell> = self.styled_cells_of_column(left).collect();
        for cell in without_quote_prefix(cells, styles)? {
            self.sheet_data
                .insert_empty_run(cell.at, columns.clone(), cell.style);
        }
        let style = self.column_style_in_force(left);
        let (min, max) = columns.into_inner();
        // Columns inserted inside a run of columns with one entry are already in it.
        if self.column_style_in_force(min) != style {
            let place = self.cols.iter().position(|col| col.max >= min);
            self.cols.insert(
                place.unwrap_or(self.cols.len()),
                Col {
                    min,
                    max,
                    width: DEFAULT_COLUMN_WIDTH / COLUMN_WIDTH_FACTOR,
                    custom_width: false,
                    hidden: false,
                    style: Some(style),
                },
            );
        }
        Ok(())
    }
}

impl StyledCell {
    fn empty(&self) -> Cell {
        Cell::EmptyCell { s: self.style }
    }
}

// The apostrophe before a text belongs to what the cell holds, which is not inherited.
fn without_quote_prefix(
    mut cells: Vec<StyledCell>,
    styles: &mut Styles,
) -> Result<Vec<StyledCell>, String> {
    let mut unquoted: HashMap<i32, i32> = HashMap::new();
    for cell in &mut cells {
        if !styles.style_is_quote_prefix(cell.style) {
            continue;
        }
        cell.style = match unquoted.get(&cell.style) {
            Some(style) => *style,
            None => {
                let style = styles.get_style_without_quote_prefix(cell.style)?;
                unquoted.insert(cell.style, style);
                style
            }
        };
    }
    cells.retain(|cell| cell.style != cell.line_style);
    Ok(cells)
}

impl Model<'_> {
    /// Refuses an insert whose new lines would hold too many cells with a style of their own.
    pub(crate) fn check_inherited_formats(&self, edit: &LineEdit) -> Result<(), String> {
        let Some((neighbour, lines)) = edit.inheriting() else {
            return Ok(());
        };
        let worksheet = self.workbook.worksheet(edit.sheet)?;
        let (cells, name) = match edit.axis {
            Axis::Row => {
                let entry = worksheet
                    .row_entry(neighbour)
                    .filter(|entry| entry.custom_format);
                let cells = worksheet.styled_cells_of_row(neighbour).count();
                (cells + usize::from(entry.is_some()), "rows")
            }
            Axis::Column => (
                worksheet.styled_cells_of_column(neighbour).count(),
                "columns",
            ),
        };
        let count = i64::from(lines.end() - lines.start()) + 1;
        if count.saturating_mul(cells as i64) > MAX_INHERITED {
            return Err(format!(
                "Cannot insert so many {name} at once because of the formatted cells beside them"
            ));
        }
        Ok(())
    }

    /// Gives the lines `edit` inserted the format of the line before them. The opposite edit
    /// takes it back with them.
    pub(crate) fn inherit_formats(&mut self, edit: &LineEdit) -> Result<(), String> {
        let Some((neighbour, lines)) = edit.inheriting() else {
            return Ok(());
        };
        let Workbook {
            styles, worksheets, ..
        } = &mut self.workbook;
        let worksheet = worksheets
            .get_mut(edit.sheet as usize)
            .ok_or("Invalid sheet index")?;
        match edit.axis {
            Axis::Row => worksheet.inherit_row_format(neighbour, lines, styles),
            Axis::Column => worksheet.inherit_column_format(neighbour, lines, styles),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::expressions::types::Area;
    use crate::UserModel;

    fn bold_cells_in_first_row(width: i32) -> UserModel<'static> {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        let cells = Area {
            sheet: 0,
            row: 1,
            column: 1,
            width,
            height: 1,
        };
        model.update_range_style(&cells, "font.b", "true").unwrap();
        model
    }

    #[test]
    fn an_insert_that_would_make_too_many_cells_is_refused_and_changes_nothing() {
        let all_other_rows = LineEdit::insert(0, Axis::Row, 2, LAST_ROW - 1);
        let model = bold_cells_in_first_row(16);
        assert!(model
            .get_model()
            .check_inherited_formats(&all_other_rows)
            .is_ok());

        let mut model = bold_cells_in_first_row(17);
        let depth = model.undo_depth();
        let before = model.to_bytes();
        assert!(model.insert_rows(0, 2, LAST_ROW - 1).is_err());
        assert_eq!(model.undo_depth(), depth);
        assert_eq!(model.to_bytes(), before);
        model.insert_rows(0, 2, 1000).unwrap();
        let cells = &model.get_model().workbook.worksheets[0].sheet_data;
        assert_eq!(cells.iter().count(), 17 * 1001);
        model.undo().unwrap();
        assert_eq!(model.to_bytes(), before);
    }
}
