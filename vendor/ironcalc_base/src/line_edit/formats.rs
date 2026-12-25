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
        let cells = inherited_cells(self.styled_cells_of_row(above), styles)?;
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
            let s = without_quote_prefix(s, styles)?;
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

    /// The column entries once the one an insert at `column` made has `width`, in the unit of
    /// [Col::width] and still not set by hand. `None` when it made no entry.
    pub(crate) fn plan_inserted_width(&self, column: i32, width: f64) -> Option<Vec<Col>> {
        let made = self
            .cols
            .iter()
            .position(|col| col.min == column && col.has_default_width())?;
        let mut cols = self.cols.clone();
        cols[made].width = width;
        Some(cols)
    }

    fn inherit_column_format(
        &mut self,
        left: i32,
        columns: RangeInclusive<i32>,
        styles: &mut Styles,
    ) -> Result<(), String> {
        for cell in inherited_cells(self.styled_cells_of_column(left), styles)? {
            self.sheet_data
                .insert_empty_run(cell.at, columns.clone(), cell.style);
        }
        let style = self.column_style_in_force(left);
        let (min, max) = columns.into_inner();
        // Columns inserted inside a run of columns with one entry are already in it.
        if self.column_style_in_force(min) != style {
            let style = without_quote_prefix(style, styles)?;
            if style == 0 {
                return Ok(());
            }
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
fn without_quote_prefix(style: i32, styles: &mut Styles) -> Result<i32, String> {
    if styles.style_is_quote_prefix(style) {
        styles.get_style_without_quote_prefix(style)
    } else {
        Ok(style)
    }
}

// Tells the cells whose style differs from the one of their line in more than the quote
// prefix. Only those make new ones.
struct Differing<'a> {
    styles: &'a Styles,
    known: HashMap<(i32, i32), bool>,
}

impl<'a> Differing<'a> {
    fn new(styles: &'a Styles) -> Self {
        Differing {
            styles,
            known: HashMap::new(),
        }
    }

    fn holds(&mut self, cell: &StyledCell) -> Result<bool, String> {
        let pair = (cell.style, cell.line_style);
        if !self.styles.style_is_quote_prefix(pair.0) && !self.styles.style_is_quote_prefix(pair.1)
        {
            return Ok(true);
        }
        if let Some(differs) = self.known.get(&pair) {
            return Ok(*differs);
        }
        let mut style = self.styles.get_style(pair.0)?;
        let mut line_style = self.styles.get_style(pair.1)?;
        style.quote_prefix = false;
        line_style.quote_prefix = false;
        let differs = style != line_style;
        self.known.insert(pair, differs);
        Ok(differs)
    }
}

fn inherited_cells(
    cells: impl Iterator<Item = StyledCell>,
    styles: &mut Styles,
) -> Result<Vec<StyledCell>, String> {
    let mut inherited = Vec::new();
    let mut differing = Differing::new(styles);
    for cell in cells {
        if differing.holds(&cell)? {
            inherited.push(cell);
        }
    }
    let mut unquoted: HashMap<i32, i32> = HashMap::new();
    for cell in &mut inherited {
        cell.style = match unquoted.get(&cell.style) {
            Some(style) => *style,
            None => {
                let style = without_quote_prefix(cell.style, styles)?;
                unquoted.insert(cell.style, style);
                style
            }
        };
    }
    Ok(inherited)
}

fn count_inherited(
    cells: impl Iterator<Item = StyledCell>,
    styles: &Styles,
) -> Result<usize, String> {
    let mut differing = Differing::new(styles);
    let mut count = 0;
    for cell in cells {
        count += usize::from(differing.holds(&cell)?);
    }
    Ok(count)
}

impl Model<'_> {
    /// Refuses inserts whose new lines would together hold too many cells with a style of
    /// their own. None of `edits` may move the line before another one.
    pub(crate) fn check_inherited_formats(&self, edits: &[LineEdit]) -> Result<(), String> {
        let mut total: i64 = 0;
        for edit in edits {
            total = total.saturating_add(self.count_inherited_formats(edit)?);
        }
        if total > MAX_INHERITED {
            let rows = edits.iter().any(|edit| edit.axis == Axis::Row);
            let name = if rows { "rows" } else { "columns" };
            return Err(format!(
                "Cannot insert so many {name} at once because of the formatted cells beside them"
            ));
        }
        Ok(())
    }

    fn count_inherited_formats(&self, edit: &LineEdit) -> Result<i64, String> {
        let Some((neighbour, lines)) = edit.inheriting() else {
            return Ok(0);
        };
        let worksheet = self.workbook.worksheet(edit.sheet)?;
        let styles = &self.workbook.styles;
        let cells = match edit.axis {
            Axis::Row => {
                let entry = worksheet
                    .row_entry(neighbour)
                    .filter(|entry| entry.custom_format);
                let cells = count_inherited(worksheet.styled_cells_of_row(neighbour), styles)?;
                cells + usize::from(entry.is_some())
            }
            Axis::Column => count_inherited(worksheet.styled_cells_of_column(neighbour), styles)?,
        };
        let count = i64::from(lines.end() - lines.start()) + 1;
        Ok(count.saturating_mul(cells as i64))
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
    use crate::constants::LAST_COLUMN;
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
            .check_inherited_formats(&[all_other_rows])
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

    #[test]
    fn inserts_that_would_together_make_too_many_cells_are_refused() {
        let mut model = bold_cells_in_first_row(200);
        model.insert_rows(0, 2, 1).unwrap();
        let rows = [(2, 50_000), (3, 50_000)];
        for run in rows {
            assert!(model.check_row_inserts(0, &[run]).is_ok());
        }
        assert!(model.check_row_inserts(0, &rows).is_err());
    }

    #[test]
    fn columns_that_would_make_too_many_cells_are_refused_and_change_nothing() {
        let bold_rows = |height| {
            let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
            let cells = Area {
                sheet: 0,
                row: 1,
                column: 1,
                width: 1,
                height,
            };
            model.update_range_style(&cells, "font.b", "true").unwrap();
            model
        };
        let all_other_columns = LAST_COLUMN - 1;
        let fits = bold_rows(1024).check_column_inserts(0, &[(2, all_other_columns)]);
        assert!(fits.is_ok());

        let mut model = bold_rows(1025);
        let depth = model.undo_depth();
        let before = model.to_bytes();
        assert!(model.insert_columns(0, 2, all_other_columns).is_err());
        assert_eq!(model.undo_depth(), depth);
        assert_eq!(model.to_bytes(), before);
    }

    #[test]
    fn cells_with_only_an_apostrophe_of_their_own_do_not_count() {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        for column in 1..=17 {
            model.set_user_input(0, 1, column, "'007").unwrap();
        }
        model.insert_rows(0, 2, LAST_ROW - 1).unwrap();
        let cells = &model.get_model().workbook.worksheets[0].sheet_data;
        assert_eq!(cells.iter().count(), 17);
    }

    #[test]
    fn the_apostrophe_of_a_row_or_column_style_is_not_inherited() {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        let workbook = &mut model.model.workbook;
        let quoted = workbook.styles.get_style_with_quote_prefix(0).unwrap();
        workbook.worksheets[0].cols = vec![Col {
            min: 2,
            max: 2,
            width: DEFAULT_COLUMN_WIDTH / COLUMN_WIDTH_FACTOR,
            custom_width: false,
            hidden: false,
            style: Some(quoted),
        }];
        workbook.worksheets[0].insert_row_entries(vec![Row {
            r: 5,
            height: DEFAULT_ROW_HEIGHT / ROW_HEIGHT_FACTOR,
            has_height: false,
            custom_format: true,
            custom_height: false,
            s: quoted,
            hidden: false,
        }]);
        model.insert_columns(0, 3, 1).unwrap();
        model.insert_rows(0, 6, 1).unwrap();
        let quoted_at = |row, column| {
            let style = model.get_model().get_style_for_cell(0, row, column);
            style.unwrap().quote_prefix
        };
        assert!(quoted_at(1, 2) && quoted_at(5, 9));
        assert!(!quoted_at(1, 3) && !quoted_at(6, 9));
    }
}
