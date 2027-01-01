//! Inserted rows take the format of the row above and inserted columns that of the column on
//! their left, as in Excel, and its size when it has one of its own. No content or hidden
//! state. In the columns the caller names, the ones of a table whose header is above, new rows
//! take the format of the row below.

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

/// Rows to insert, with the format each part of them takes.
#[derive(Clone, Debug, PartialEq)]
pub struct RowInsert {
    pub first: i32,
    pub count: i32,
    /// The ranges of columns, `(first, last)`, whose new cells take the format of the row
    /// below the new ones instead of the one above.
    pub from_below: Vec<(i32, i32)>,
}

// What the new lines get, read before the edit moves anything.
#[derive(Default)]
pub(crate) struct InheritedFormats {
    cells: Vec<StyledCell>,
    row_entry: Option<Row>,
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

    // The entry of the rows inserted under `above`: its style and a height set by hand. One
    // that only comes from the content above is not theirs.
    fn entry_of_new_rows(&self, above: i32) -> Option<Row> {
        let entry = self.row_entry(above)?;
        let custom_height = entry.custom_height && entry.height > 0.0;
        (entry.custom_format || custom_height).then(|| Row {
            r: above,
            height: if custom_height {
                entry.height
            } else {
                DEFAULT_ROW_HEIGHT / ROW_HEIGHT_FACTOR
            },
            has_height: custom_height,
            custom_format: entry.custom_format,
            custom_height,
            s: if entry.custom_format { entry.s } else { 0 },
            hidden: false,
        })
    }

    fn row_style_in_force(&self, row: i32) -> Option<i32> {
        self.row_entry(row)
            .filter(|entry| entry.custom_format)
            .map(|entry| entry.s)
    }

    // The cells of a new row at `at`: like the row above, and in `from_below` like the row
    // that is at `at` now.
    fn styled_cells_of_new_row(
        &self,
        at: i32,
        from_below: &[(i32, i32)],
    ) -> Result<Vec<StyledCell>, String> {
        let is_from_below = |column: i32| {
            from_below
                .iter()
                .any(|(first, last)| (*first..=*last).contains(&column))
        };
        let mut cells: Vec<StyledCell> = self
            .styled_cells_of_row(at - 1)
            .filter(|cell| !is_from_below(cell.at))
            .collect();
        let new_row = self.row_style_in_force(at - 1);
        let row_below = self.row_style_in_force(at);
        for (first, last) in from_below {
            let columns = self.column_styles(*first, *last)?;
            let mut wanted: Vec<i32> = columns
                .iter()
                .map(|column| row_below.unwrap_or(*column))
                .collect();
            for (column, cell) in self.sheet_data.row_cells(at) {
                if (*first..=*last).contains(&column) {
                    wanted[(column - first) as usize] = cell.get_style();
                }
            }
            cells.extend(
                (*first..)
                    .zip(wanted)
                    .zip(columns)
                    .map(|((at, style), column)| StyledCell {
                        at,
                        style,
                        line_style: new_row.unwrap_or(column),
                    })
                    .filter(|cell| cell.style != cell.line_style),
            );
        }
        cells.sort_by_key(|cell| cell.at);
        cells.dedup_by_key(|cell| cell.at);
        Ok(cells)
    }

    fn give_row_format(
        &mut self,
        rows: RangeInclusive<i32>,
        cells: &[StyledCell],
        entry: Option<Row>,
    ) {
        if !cells.is_empty() {
            for row in rows.clone() {
                self.sheet_data
                    .insert_row(row, cells.iter().map(|cell| (cell.at, cell.empty())));
            }
        }
        if let Some(entry) = entry {
            self.insert_row_entries(rows.map(|r| Row { r, ..entry.clone() }).collect());
        }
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

fn differing_cells(mut cells: Vec<StyledCell>, styles: &Styles) -> Result<Vec<StyledCell>, String> {
    let mut differing = Differing::new(styles);
    let mut failed = None;
    cells.retain(|cell| {
        differing.holds(cell).unwrap_or_else(|error| {
            failed = Some(error);
            false
        })
    });
    failed.map_or(Ok(cells), Err)
}

fn take_quote_prefixes(cells: &mut [StyledCell], styles: &mut Styles) -> Result<(), String> {
    let mut unquoted: HashMap<i32, i32> = HashMap::new();
    for cell in cells {
        cell.style = match unquoted.get(&cell.style) {
            Some(style) => *style,
            None => {
                let style = without_quote_prefix(cell.style, styles)?;
                unquoted.insert(cell.style, style);
                style
            }
        };
    }
    Ok(())
}

fn too_many(axis: Axis) -> String {
    let name = if axis == Axis::Row { "rows" } else { "columns" };
    format!("Cannot insert so many {name} at once because of the formatted cells beside them")
}

impl Model<'_> {
    /// Refuses inserts whose new lines would together hold too many cells with a style of
    /// their own. None of `runs` may move the lines beside another one.
    pub(crate) fn check_inherited_formats<'r>(
        &self,
        axis: Axis,
        runs: impl Iterator<Item = (LineEdit, &'r [(i32, i32)])>,
    ) -> Result<(), String> {
        let mut total: i64 = 0;
        for (edit, from_below) in runs {
            let formats = self.read_formats(&edit, from_below)?;
            total = total.saturating_add(formats.made_by(&edit));
        }
        if total > MAX_INHERITED {
            return Err(too_many(axis));
        }
        Ok(())
    }

    /// The format the lines `edit` inserts will take, or an error when they would hold too
    /// many cells. It is read before the edit, whose neighbours stay as they are.
    pub(crate) fn formats_to_inherit(
        &self,
        edit: &LineEdit,
        from_below: &[(i32, i32)],
    ) -> Result<InheritedFormats, String> {
        let formats = self.read_formats(edit, from_below)?;
        if formats.made_by(edit) > MAX_INHERITED {
            return Err(too_many(edit.axis));
        }
        Ok(formats)
    }

    fn read_formats(
        &self,
        edit: &LineEdit,
        from_below: &[(i32, i32)],
    ) -> Result<InheritedFormats, String> {
        let Some((neighbour, lines)) = edit.inheriting() else {
            return Ok(InheritedFormats::default());
        };
        let worksheet = self.workbook.worksheet(edit.sheet)?;
        let styles = &self.workbook.styles;
        let line_style = match edit.axis {
            Axis::Row => worksheet.row_style_in_force(neighbour).unwrap_or(0),
            Axis::Column => worksheet.column_style_in_force(neighbour),
        };
        if styles.style_is_quote_prefix(line_style) {
            // Taking the prefix off fails for a style that cannot be read, and by then the
            // lines have moved.
            styles.get_style(line_style)?;
        }
        let (cells, row_entry) = match edit.axis {
            Axis::Row => (
                worksheet.styled_cells_of_new_row(*lines.start(), from_below)?,
                worksheet.entry_of_new_rows(neighbour),
            ),
            Axis::Column => (worksheet.styled_cells_of_column(neighbour).collect(), None),
        };
        Ok(InheritedFormats {
            cells: differing_cells(cells, styles)?,
            row_entry,
        })
    }

    /// Gives `formats` to the lines `edit` inserted. The opposite edit takes them back with
    /// the lines.
    pub(crate) fn inherit_formats(
        &mut self,
        edit: &LineEdit,
        mut formats: InheritedFormats,
    ) -> Result<(), String> {
        let Some((_, lines)) = edit.inheriting() else {
            return Ok(());
        };
        let Workbook {
            styles, worksheets, ..
        } = &mut self.workbook;
        let worksheet = worksheets
            .get_mut(edit.sheet as usize)
            .ok_or("Invalid sheet index")?;
        take_quote_prefixes(&mut formats.cells, styles)?;
        match edit.axis {
            Axis::Row => {
                if let Some(entry) = &mut formats.row_entry {
                    entry.s = without_quote_prefix(entry.s, styles)?;
                }
                worksheet.give_row_format(lines, &formats.cells, formats.row_entry);
            }
            Axis::Column => {
                let runs: Vec<(i32, i32)> = formats
                    .cells
                    .iter()
                    .map(|cell| (cell.at, cell.style))
                    .collect();
                worksheet.sheet_data.insert_empty_runs(&lines, &runs);
            }
        }
        Ok(())
    }

    /// Gives `count` columns just inserted at `column` the style and the width of the one on
    /// their left, shown even when it is hidden. One with no width of its own gives them
    /// `by_default`, not marked as set by hand. Returns the column entries before and after
    /// when they change.
    pub(crate) fn inherit_column_entry(
        &mut self,
        sheet: u32,
        column: i32,
        count: i32,
        by_default: f64,
    ) -> Result<Option<(Vec<Col>, Vec<Col>)>, String> {
        let edit = LineEdit::insert(sheet, Axis::Column, column, count);
        let Some((left, columns)) = edit.inheriting() else {
            return Ok(None);
        };
        let Workbook {
            styles, worksheets, ..
        } = &mut self.workbook;
        let worksheet = worksheets
            .get_mut(sheet as usize)
            .ok_or("Invalid sheet index")?;
        let entry = match worksheet.column_entry(left) {
            Some(entry) => {
                let style = entry
                    .style
                    .map(|style| without_quote_prefix(style, styles))
                    .transpose()?;
                // A file may hide a column by giving it no width.
                let is_sized = entry.width > 0.0 && !entry.has_default_width();
                (style.unwrap_or(0) != 0 || is_sized).then(|| Col {
                    width: if is_sized {
                        entry.width
                    } else {
                        DEFAULT_COLUMN_WIDTH / COLUMN_WIDTH_FACTOR
                    },
                    custom_width: is_sized && entry.custom_width,
                    hidden: false,
                    style,
                    ..entry
                })
            }
            None => None,
        };
        let Some(new) = worksheet.plan_inserted_columns(columns, entry, by_default) else {
            return Ok(None);
        };
        let old = std::mem::replace(&mut worksheet.cols, new.clone());
        Ok(Some((old, new)))
    }
}

impl InheritedFormats {
    // The cells and row entries it comes to in the lines of `edit`.
    fn made_by(&self, edit: &LineEdit) -> i64 {
        let Some((_, lines)) = edit.inheriting() else {
            return 0;
        };
        let count = i64::from(lines.end() - lines.start()) + 1;
        let each = self.cells.len() + usize::from(self.row_entry.is_some());
        count.saturating_mul(each as i64)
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

    fn rows(first: i32, count: i32) -> RowInsert {
        RowInsert {
            first,
            count,
            from_below: Vec::new(),
        }
    }

    #[test]
    fn cells_taken_from_the_row_below_count() {
        let mut model = bold_cells_in_first_row(200);
        model.insert_rows(0, 1, 1).unwrap();
        let mut insert = rows(2, 100_000);
        assert!(model
            .check_row_inserts(0, std::slice::from_ref(&insert))
            .is_ok());
        insert.from_below = vec![(1, 200)];
        assert!(model.check_row_inserts(0, &[insert]).is_err());
    }

    #[test]
    fn an_insert_that_would_make_too_many_cells_is_refused_and_changes_nothing() {
        let model = bold_cells_in_first_row(16);
        assert!(model.check_row_inserts(0, &[rows(2, LAST_ROW - 1)]).is_ok());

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
        let runs = [rows(2, 50_000), rows(3, 50_000)];
        for run in &runs {
            assert!(model
                .check_row_inserts(0, std::slice::from_ref(run))
                .is_ok());
        }
        assert!(model.check_row_inserts(0, &runs).is_err());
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
