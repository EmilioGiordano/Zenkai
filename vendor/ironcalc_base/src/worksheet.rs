use crate::constants::{self, LAST_COLUMN, LAST_ROW};
use crate::expressions::utils::{is_valid_column_number, is_valid_row};
use crate::model::CellStructure;
use crate::user_model::history::KeptCell;
use crate::{expressions::token::Error, types::*};

#[derive(Debug, PartialEq, Eq)]
pub struct WorksheetDimension {
    pub min_row: i32,
    pub max_row: i32,
    pub min_column: i32,
    pub max_column: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavigationDirection {
    Left,
    Right,
    Up,
    Down,
}

#[cfg(test)]
thread_local! {
    // The row entries `EntriesInForce` looked at in this thread.
    pub(crate) static ENTRIES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The first entry of each row of a sorted slice, the one in force. A file can repeat a row
/// any number of times, so the repeats are jumped over in steps that double.
pub(crate) struct EntriesInForce<'a> {
    rest: &'a [Row],
}

impl<'a> Iterator for EntriesInForce<'a> {
    type Item = &'a Row;

    fn next(&mut self) -> Option<&'a Row> {
        let rows = self.rest;
        let entry = rows.first()?;
        let repeats_it = |other: &Row| {
            #[cfg(test)]
            ENTRIES_READ.with(|read| read.set(read.get() + 1));
            other.r == entry.r
        };
        let mut reach = 1;
        while rows.get(reach).is_some_and(repeats_it) {
            reach *= 2;
        }
        // The entry at half the reach repeats the row, or is the first one itself.
        let known = reach / 2;
        let within = &rows[known..reach.min(rows.len())];
        let after = known + within.partition_point(repeats_it);
        self.rest = &rows[after..];
        Some(entry)
    }
}

impl Worksheet {
    pub fn get_name(&self) -> String {
        self.name.clone()
    }

    pub fn get_sheet_id(&self) -> u32 {
        self.sheet_id
    }

    pub fn set_name(&mut self, name: &str) {
        self.name = name.to_string();
    }

    pub fn cell(&self, row: i32, column: i32) -> Option<&Cell> {
        self.sheet_data.get(row, column)
    }

    pub(crate) fn cell_mut(&mut self, row: i32, column: i32) -> Option<&mut Cell> {
        self.sheet_data.get_mut(row, column)
    }

    pub(crate) fn update_cell(
        &mut self,
        row: i32,
        column: i32,
        new_cell: Cell,
    ) -> Result<(), String> {
        // validate row and column arg before updating cell of worksheet
        if !is_valid_row(row) || !is_valid_column_number(column) {
            return Err("Incorrect row or column".to_string());
        }

        self.sheet_data.insert(row, column, new_cell);
        Ok(())
    }

    // See: get_style_for_cell
    pub(crate) fn get_row_column_style(&self, row_index: i32, column_index: i32) -> i32 {
        if let Some(row) = self.row_entry(row_index) {
            if row.custom_format {
                return row.s;
            }
        }
        let cols = &self.cols;
        for column in cols.iter() {
            let min = column.min;
            let max = column.max;
            if column_index >= min && column_index <= max {
                return column.style.unwrap_or(0);
            }
        }
        0
    }

    pub fn get_style(&self, row: i32, column: i32) -> i32 {
        match self.sheet_data.get(row, column) {
            Some(cell) => cell.get_style(),
            None => self.get_row_column_style(row, column),
        }
    }

    pub fn set_style(&mut self, style_index: i32) -> Result<(), String> {
        self.cols = vec![Col {
            min: 1,
            max: constants::LAST_COLUMN,
            width: constants::DEFAULT_COLUMN_WIDTH,
            custom_width: false,
            style: Some(style_index),
            hidden: false,
        }];
        Ok(())
    }

    pub fn set_column_style(&mut self, column: i32, style_index: i32) -> Result<(), String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }
        if let Some(cols) = self.plan_column_styles(column, column, &[Some(style_index)]) {
            self.cols = cols;
        }
        Ok(())
    }

    pub fn set_row_style(&mut self, row: i32, style_index: i32) -> Result<(), String> {
        // FIXME: This is a HACK
        let custom_format = style_index != 0;
        if let Some(r) = self.row_entry_mut(row) {
            r.s = style_index;
            r.custom_format = custom_format;
            return Ok(());
        }
        self.insert_row_entry(Row {
            height: constants::DEFAULT_ROW_HEIGHT / constants::ROW_HEIGHT_FACTOR,
            has_height: false,
            r: row,
            custom_format,
            custom_height: false,
            s: style_index,
            hidden: false,
        });
        Ok(())
    }

    pub fn delete_row_style(&mut self, row: i32) -> Result<(), String> {
        if let Some(r) = self.row_entry_mut(row) {
            r.s = 0;
            r.custom_format = false;
        }
        Ok(())
    }

    pub fn delete_column_style(&mut self, column: i32) -> Result<(), String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }
        if let Some(cols) = self.plan_column_styles(column, column, &[None]) {
            self.cols = cols;
        }
        Ok(())
    }

    pub fn set_cell_style(
        &mut self,
        row: i32,
        column: i32,
        style_index: i32,
    ) -> Result<(), String> {
        match self.cell_mut(row, column) {
            Some(cell) => {
                cell.set_style(style_index);
            }
            None => {
                self.cell_clear_contents_with_style(row, column, style_index)?;
            }
        }
        Ok(())

        // TODO: cleanup check if the old cell style is still in use
    }

    pub fn set_cell_with_formula(
        &mut self,
        row: i32,
        column: i32,
        index: i32,
        style: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_formula(index, style);
        self.update_cell(row, column, cell)
    }

    pub fn set_cell_with_dynamic_formula(
        &mut self,
        row: i32,
        column: i32,
        index: i32,
        style: i32,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_array_formula(
            index,
            style,
            (width, height),
            ArrayKind::Dynamic,
            FormulaValue::Unevaluated,
        );
        self.update_cell(row, column, cell)
    }

    pub fn set_cell_with_array_formula(
        &mut self,
        row: i32,
        column: i32,
        index: i32,
        style: i32,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_array_formula(
            index,
            style,
            (width, height),
            ArrayKind::Cse,
            FormulaValue::Unevaluated,
        );
        self.update_cell(row, column, cell)
    }

    pub fn set_cell_with_number(
        &mut self,
        row: i32,
        column: i32,
        value: f64,
        style: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_number(value, style);
        self.update_cell(row, column, cell)
    }

    pub fn set_cell_with_string(
        &mut self,
        row: i32,
        column: i32,
        index: i32,
        style: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_string(index, style);
        self.update_cell(row, column, cell)
    }

    pub fn set_cell_with_boolean(
        &mut self,
        row: i32,
        column: i32,
        value: bool,
        style: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_boolean(value, style);
        self.update_cell(row, column, cell)
    }

    pub fn set_cell_with_error(
        &mut self,
        row: i32,
        column: i32,
        error: Error,
        style: i32,
    ) -> Result<(), String> {
        let cell = Cell::new_error(error, style);
        self.update_cell(row, column, cell)
    }

    pub fn cell_clear_contents(&mut self, row: i32, column: i32) -> Result<(), String> {
        let s = self.get_style(row, column);
        let cell = Cell::EmptyCell { s };
        self.update_cell(row, column, cell)
    }

    pub fn cell_clear_contents_with_style(
        &mut self,
        row: i32,
        column: i32,
        style: i32,
    ) -> Result<(), String> {
        let cell = Cell::EmptyCell { s: style };
        self.update_cell(row, column, cell)
    }

    // As in Excel, a cell a spill leaves survives only as a styled empty cell when it has a
    // style of its own; otherwise it is removed so the used range shrinks with the spill.
    pub fn cell_clear_spill(&mut self, row: i32, column: i32) -> Result<(), String> {
        let style = self.get_style(row, column);
        if style == self.get_row_column_style(row, column) {
            self.sheet_data.remove(row, column);
            Ok(())
        } else {
            self.cell_clear_contents_with_style(row, column, style)
        }
    }

    // Clears what the dynamic formula at `anchor` spilled over `size` cells. One of them can
    // hold what was entered in it since the last evaluation, and keeps it.
    pub(crate) fn clear_spill_of(&mut self, anchor: (i32, i32), size: (i32, i32)) {
        for row in anchor.0..anchor.0 + size.1 {
            for column in anchor.1..anchor.1 + size.0 {
                let is_left_by_spill = match self.cell(row, column) {
                    Some(Cell::EmptyCell { .. }) => true,
                    Some(cell) => cell.spill_anchor() == Some(anchor),
                    None => false,
                };
                if is_left_by_spill && (row, column) != anchor {
                    // We ignore errors here
                    let _ = self.cell_clear_spill(row, column);
                }
            }
        }
    }

    pub fn set_frozen_rows(&mut self, frozen_rows: i32) -> Result<(), String> {
        if frozen_rows < 0 {
            return Err("Frozen rows cannot be negative".to_string());
        }
        if frozen_rows >= constants::LAST_ROW {
            return Err("Too many rows".to_string());
        }
        self.frozen_rows = frozen_rows;
        Ok(())
    }

    pub fn set_frozen_columns(&mut self, frozen_columns: i32) -> Result<(), String> {
        if frozen_columns < 0 {
            return Err("Frozen columns cannot be negative".to_string());
        }
        if frozen_columns >= constants::LAST_COLUMN {
            return Err("Too many columns".to_string());
        }
        self.frozen_columns = frozen_columns;
        Ok(())
    }

    /// Changes the hidden status of a row.
    pub fn set_row_hidden(&mut self, row: i32, hidden: bool) -> Result<(), String> {
        if !is_valid_row(row) {
            return Err(format!("Row number '{row}' is not valid."));
        }

        if let Some(r) = self.row_entry_mut(row) {
            r.hidden = hidden;
            return Ok(());
        }
        self.insert_row_entry(Row {
            height: constants::DEFAULT_ROW_HEIGHT / constants::ROW_HEIGHT_FACTOR,
            has_height: false,
            r: row,
            custom_format: false,
            custom_height: false,
            s: 0,
            hidden,
        });
        Ok(())
    }

    /// Changes the height of a row.
    ///   * If the row does not a have a style we add it.
    ///   * If it has we modify the height and make sure it is applied.
    ///
    /// Fails if row index is outside allowed range or height is negative or not finite.
    pub fn set_row_height(&mut self, row: i32, height: f64) -> Result<(), String> {
        if !is_valid_row(row) {
            return Err(format!("Row number '{row}' is not valid."));
        }
        if !height.is_finite() {
            return Err(format!("Can not set a height that is not finite: {height}"));
        }
        if height < 0.0 {
            return Err(format!("Can not set a negative height: {height}"));
        }
        let hidden = self.is_row_hidden(row)?;
        if let Some(r) = self.row_entry_mut(row) {
            r.height = height / constants::ROW_HEIGHT_FACTOR;
            r.has_height = true;
            r.custom_height = true;
            return Ok(());
        }
        self.insert_row_entry(Row {
            height: height / constants::ROW_HEIGHT_FACTOR,
            has_height: true,
            r: row,
            custom_format: false,
            custom_height: true,
            s: 0,
            hidden,
        });
        Ok(())
    }

    // The positions in `rows` of the entries of `row`, which its order keeps together.
    pub(crate) fn row_entries(&self, row: i32) -> std::ops::Range<usize> {
        let start = self.rows.partition_point(|r| r.r < row);
        let end = self.rows.partition_point(|r| r.r <= row);
        start..end
    }

    // The position in `rows` of the entry in force for `row`. Found without walking the
    // other entries of the row, which a file can repeat any number of times.
    pub(crate) fn row_entry_position(&self, row: i32) -> Option<usize> {
        let at = self.rows.partition_point(|r| r.r < row);
        self.rows.get(at).is_some_and(|r| r.r == row).then_some(at)
    }

    /// The entry in force for `row`, the first that names it, if it has one.
    pub fn row_entry(&self, row: i32) -> Option<&Row> {
        self.row_entry_position(row)
            .and_then(|at| self.rows.get(at))
    }

    /// Every entry of the rows `first` to `last`, in row order.
    pub fn row_entries_in(&self, first: i32, last: i32) -> &[Row] {
        let start = self.rows.partition_point(|r| r.r < first);
        let end = self.rows.partition_point(|r| r.r <= last);
        &self.rows[start..end.max(start)]
    }

    /// The entry in force of each of the rows `first` to `last` that has one, in row order.
    pub(crate) fn row_entries_in_force(&self, first: i32, last: i32) -> EntriesInForce<'_> {
        EntriesInForce {
            rest: self.row_entries_in(first, last),
        }
    }

    fn row_entry_mut(&mut self, row: i32) -> Option<&mut Row> {
        let at = self.row_entry_position(row)?;
        self.rows.get_mut(at)
    }

    // Only for a row that has no entry.
    fn insert_row_entry(&mut self, entry: Row) {
        let at = self.rows.partition_point(|r| r.r < entry.r);
        self.rows.insert(at, entry);
    }

    /// Adds `entries`, for rows that have none, in row order, in one pass over the sheet's
    /// entries.
    pub(crate) fn insert_row_entries(&mut self, mut entries: Vec<Row>) {
        if entries.is_empty() {
            return;
        }
        entries.sort_by_key(|r| r.r);
        if self.rows.is_empty() {
            self.rows = entries;
            return;
        }
        let rows = std::mem::take(&mut self.rows);
        let mut merged = Vec::with_capacity(rows.len() + entries.len());
        let mut pending = entries.into_iter().peekable();
        for row in rows {
            while let Some(entry) = pending.next_if(|entry| entry.r < row.r) {
                merged.push(entry);
            }
            merged.push(row);
        }
        merged.extend(pending);
        self.rows = merged;
    }

    /// Puts the row entries in row order, the entries of a row in the order they had, as
    /// every edit keeps them. For entries that come from a file or from bytes.
    pub(crate) fn sort_row_entries(&mut self) {
        self.rows.sort_by_key(|r| r.r);
    }

    // Found by binary search, unlike `remove_row_entries`: undo calls it once per row.
    pub(crate) fn remove_row_entry(&mut self, row: i32) {
        let entries = self.row_entries(row);
        self.rows.drain(entries);
    }

    // Only the style is restored. Undo runs in reverse order, so a row with no old entry had
    // no height or hidden state either, and loses the entry the edit made.
    pub(crate) fn restore_row_style(&mut self, row: i32, old: Option<&Row>) {
        let Some(old) = old else {
            self.remove_row_entry(row);
            return;
        };
        if let Some(entry) = self.row_entry_mut(row) {
            entry.s = old.s;
            entry.custom_format = old.custom_format;
        }
    }

    // Only the height is restored. Undo runs in reverse order, so the entry set_row_height
    // makes here is the one the edit being undone made: a row with no old entry had no
    // style or hidden state, and loses the entry.
    pub(crate) fn restore_row_height(&mut self, row: i32, old: Option<&Row>) -> Result<(), String> {
        let current = self.row_height(row)?;
        self.set_row_height(row, current)?;
        let entries = self.row_entries(row);
        match old {
            Some(old) => {
                for r in &mut self.rows[entries] {
                    r.height = old.height;
                    r.has_height = old.has_height;
                    r.custom_height = old.custom_height;
                }
            }
            None => {
                self.rows.drain(entries);
            }
        }
        Ok(())
    }

    /// Changes the width of a column.
    ///   * If the column does not a have a width we simply add it
    ///   * If it has, it might be part of a range and we need to split the range.
    ///
    /// Fails if column index is outside allowed range or width is negative.
    pub fn set_column_width(&mut self, column: i32, width: f64) -> Result<(), String> {
        let style = self.get_column_style(column)?;
        let hidden = self.is_column_hidden(column)?;
        self.set_column_width_and_style(column, width, hidden, style)?;
        // A width the user sets stays custom even when it equals the default.
        if let Some(entry) = self
            .cols
            .iter_mut()
            .find(|c| c.min == column && c.max == column)
        {
            entry.custom_width = true;
        }
        Ok(())
    }

    pub fn set_column_hidden(&mut self, column: i32, hidden: bool) -> Result<(), String> {
        let width = self
            .get_actual_column_width(column)
            .unwrap_or(constants::DEFAULT_COLUMN_WIDTH);
        let style = self.get_column_style(column)?;
        self.set_column_width_and_style(column, width, hidden, style)?;
        if !hidden && style.is_none() {
            // Hiding a column that had no entry made one at the default width; showing it
            // again drops that entry, as Excel writes no `<col>` for a default column.
            self.cols.retain(|c| {
                !(c.min == column
                    && c.max == column
                    && !c.hidden
                    && c.style.is_none()
                    && c.has_default_width())
            });
        }
        Ok(())
    }

    // Only the width is restored: style and hidden state may have changed since. A column
    // with no previous entry keeps one only while it carries a style or is hidden.
    pub(crate) fn restore_column_width(
        &mut self,
        column: i32,
        old: Option<&Col>,
    ) -> Result<(), String> {
        let style = self.get_column_style(column)?;
        let hidden = self.is_column_hidden(column)?;
        let width = self.get_actual_column_width(column)?;
        self.set_column_width_and_style(column, width, hidden, style)?;
        let Some(index) = self
            .cols
            .iter()
            .position(|c| c.min == column && c.max == column)
        else {
            return Ok(());
        };
        match old {
            Some(old) => {
                self.cols[index].width = old.width;
                self.cols[index].custom_width = old.custom_width;
            }
            None if style.is_none() && !hidden => {
                self.cols.remove(index);
            }
            None => {
                self.cols[index].width =
                    constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR;
                self.cols[index].custom_width = false;
            }
        }
        Ok(())
    }

    pub(crate) fn set_column_width_and_style(
        &mut self,
        column: i32,
        width: f64,
        hidden: bool,
        style: Option<i32>,
    ) -> Result<(), String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }
        if width < 0.0 {
            return Err(format!("Can not set a negative width: {width}"));
        }
        let cols = &mut self.cols;
        let col = Col {
            min: column,
            max: column,
            width: width / constants::COLUMN_WIDTH_FACTOR,
            custom_width: width != constants::DEFAULT_COLUMN_WIDTH,
            style,
            hidden,
        };
        let mut index = 0;
        let mut split = false;
        for c in cols.iter_mut() {
            let min = c.min;
            let max = c.max;
            if min <= column && column <= max {
                if min == column && max == column {
                    c.style = style;
                    c.width = width / constants::COLUMN_WIDTH_FACTOR;
                    c.custom_width = width != constants::DEFAULT_COLUMN_WIDTH;
                    c.hidden = hidden;
                    return Ok(());
                }
                split = true;
                break;
            }
            if column < min {
                // We passed, we should insert at index
                break;
            }
            index += 1;
        }
        if split {
            let min = cols[index].min;
            let max = cols[index].max;
            let pre = Col {
                min,
                max: column - 1,
                width: cols[index].width,
                custom_width: cols[index].custom_width,
                style: cols[index].style,
                hidden: cols[index].hidden,
            };
            let post = Col {
                min: column + 1,
                max,
                width: cols[index].width,
                custom_width: cols[index].custom_width,
                style: cols[index].style,
                hidden: cols[index].hidden,
            };
            cols.remove(index);
            if column != max {
                cols.insert(index, post);
            }
            cols.insert(index, col);
            if column != min {
                cols.insert(index, pre);
            }
        } else {
            cols.insert(index, col);
        }
        Ok(())
    }

    /// Return the width of a column in pixels
    pub fn get_column_width(&self, column: i32) -> Result<f64, String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }

        let cols = &self.cols;
        for col in cols {
            let min = col.min;
            let max = col.max;
            if column >= min && column <= max {
                if col.hidden {
                    return Ok(0.0);
                }
                if col.custom_width {
                    return Ok(col.width * constants::COLUMN_WIDTH_FACTOR);
                }
                break;
            }
        }
        Ok(constants::DEFAULT_COLUMN_WIDTH)
    }

    /// Return the actual width of a column in pixels, ignoring hidden status
    pub fn get_actual_column_width(&self, column: i32) -> Result<f64, String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }

        let cols = &self.cols;
        for col in cols {
            let min = col.min;
            let max = col.max;
            if column >= min && column <= max {
                if col.custom_width {
                    return Ok(col.width * constants::COLUMN_WIDTH_FACTOR);
                }
                break;
            }
        }
        Ok(constants::DEFAULT_COLUMN_WIDTH)
    }

    /// Returns true if the column is hidden
    pub fn is_column_hidden(&self, column: i32) -> Result<bool, String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }

        let cols = &self.cols;
        for col in cols {
            let min = col.min;
            let max = col.max;
            if column >= min && column <= max {
                return Ok(col.hidden);
            }
        }
        Ok(false)
    }

    /// Returns if a row is hidden
    pub fn is_row_hidden(&self, row: i32) -> Result<bool, String> {
        if !is_valid_row(row) {
            return Err(format!("Row number '{row}' is not valid."));
        }
        Ok(self.row_entry(row).is_some_and(|r| r.hidden))
    }

    /// Returns the column style index if present
    pub fn get_column_style(&self, column: i32) -> Result<Option<i32>, String> {
        if !is_valid_column_number(column) {
            return Err(format!("Column number '{column}' is not valid."));
        }

        let cols = &self.cols;
        for col in cols {
            let min = col.min;
            let max = col.max;
            if column >= min && column <= max {
                return Ok(col.style);
            }
        }
        Ok(None)
    }

    // Removes the cells, and the spill of each dynamic array among them.
    pub(crate) fn remove_cells(&mut self, cells: &[KeptCell]) {
        for kept in cells {
            self.sheet_data.remove(kept.row, kept.column);
        }
        for kept in cells {
            if let Some(size) = kept.cell.dynamic_range() {
                self.clear_spill_of((kept.row, kept.column), size);
            }
        }
    }

    /// Takes back a cell an edit made.
    pub(crate) fn remove_cell(&mut self, row: i32, column: i32) -> Result<(), String> {
        self.sheet_data.remove_undone(row, column);
        Ok(())
    }

    /// Returns the height of a row in pixels
    pub fn row_height(&self, row: i32) -> Result<f64, String> {
        if !is_valid_row(row) {
            return Err(format!("Row number '{row}' is not valid."));
        }

        match self.row_entry(row) {
            Some(r) if r.hidden => Ok(0.0),
            Some(r) => Ok(r.height * constants::ROW_HEIGHT_FACTOR),
            None => Ok(constants::DEFAULT_ROW_HEIGHT),
        }
    }

    /// Calculates dimension of the sheet. This function isn't cheap to calculate.
    pub fn dimension(&self) -> WorksheetDimension {
        // FIXME: It's probably better to just track the size as operations happen.
        if self.sheet_data.is_empty() {
            return WorksheetDimension {
                min_row: 1,
                max_row: 1,
                min_column: 1,
                max_column: 1,
            };
        }

        let rows = self.sheet_data.first_row().zip(self.sheet_data.last_row());
        let dimension = rows.zip(self.sheet_data.column_bounds()).map(
            |((min_row, max_row), (min_column, max_column))| WorksheetDimension {
                min_row,
                min_column,
                max_row,
                max_column,
            },
        );

        dimension.unwrap_or(WorksheetDimension {
            min_row: 1,
            max_row: 1,
            min_column: 1,
            max_column: 1,
        })
    }

    /// Returns true if cell is completely empty.
    /// Cell with formula that evaluates to empty string is not considered empty.
    pub fn is_empty_cell(&self, row: i32, column: i32) -> Result<bool, String> {
        if !is_valid_column_number(column) || !is_valid_row(row) {
            return Err("Row or column is outside valid range.".to_string());
        }

        let is_empty = match self.sheet_data.get(row, column) {
            Some(cell) => matches!(cell, Cell::EmptyCell { .. }),
            None => true,
        };

        Ok(is_empty)
    }

    // Returns:
    // - If it is an anchor for a dynamic array => full range
    // - If it is an anchor for an array formula => full range
    // - If it is a single cell with a formula => SingleCell
    // - If it is a single cell without formula => Error
    // - If it is a spill cell => Error
    // - Any other case => Error
    pub(crate) fn get_cell_spill(&self, row: i32, column: i32) -> Result<(i32, i32), String> {
        if !is_valid_column_number(column) || !is_valid_row(row) {
            return Err("Row or column is outside valid range.".to_string());
        }

        let cell = match self.cell(row, column) {
            Some(c) => c,
            None => return Err("Cell does not exist.".to_string()),
        };
        match cell {
            Cell::ArrayFormula(array) => Ok((array.r.0, array.r.1)),
            Cell::CellFormula { .. } => Ok((1, 1)),
            _ => Err("Cell does not contain a formula.".to_string()),
        }
    }

    /// Returns true if cell is part of an array formula. This includes both anchor and spill cells.
    pub(crate) fn get_cell_structure(
        &self,
        row: i32,
        column: i32,
    ) -> Result<CellStructure, String> {
        if !is_valid_column_number(column) || !is_valid_row(row) {
            return Err("Row or column is outside valid range.".to_string());
        }

        let cell = match self.cell(row, column) {
            Some(c) => c,
            None => return Ok(CellStructure::SingleCell),
        };
        match cell {
            Cell::ArrayFormula(array) => Ok(match array.kind {
                ArrayKind::Cse | ArrayKind::DataTable(_) => {
                    CellStructure::ArrayFormula { range: array.r }
                }
                ArrayKind::Dynamic => CellStructure::DynamicFormula { range: array.r },
            }),
            Cell::SpillCell(spill) => {
                let a = spill.a;
                let anchor_cell = match self.cell(a.0, a.1) {
                    Some(c) => c,
                    None => return Err("Invalid spill reference".to_string()),
                };
                match anchor_cell {
                    Cell::ArrayFormula(array) => Ok(match array.kind {
                        ArrayKind::Cse | ArrayKind::DataTable(_) => CellStructure::SpillArray {
                            anchor: (a.0, a.1),
                            range: array.r,
                        },
                        ArrayKind::Dynamic => CellStructure::SpillDynamic {
                            anchor: (a.0, a.1),
                            range: array.r,
                        },
                    }),
                    _ => Err("Spill cell does not reference an array formula".to_string()),
                }
            }
            _ => Ok(CellStructure::SingleCell),
        }
    }

    /// It provides convenient method for user navigation in the spreadsheet by jumping to edges.
    /// Spreadsheet engines usually allow this method of navigation by using CTRL+arrows.
    /// Behaviour summary:
    /// - if starting cell is empty then find first non empty cell in given direction
    /// - if starting cell is not empty, and neighbour in given direction is empty, then find
    ///   first non empty cell in given direction
    /// - if starting cell is not empty, and neighbour in given direction is also not empty, then
    ///   find last non empty cell in given direction
    pub fn navigate_to_edge_in_direction(
        &self,
        row: i32,
        column: i32,
        direction: NavigationDirection,
    ) -> Result<(i32, i32), String> {
        if !is_valid_column_number(column) || !is_valid_row(row) {
            return Err("Row or column is outside valid range.".to_string());
        }

        let start_cell = (row, column);
        let neighbour_cell = if let Some(cell) = step_in_direction(start_cell, direction) {
            cell
        } else {
            return Ok((start_cell.0, start_cell.1));
        };

        if self.is_empty_cell(start_cell.0, start_cell.1)? {
            // Find first non-empty cell or move to the end.
            let found_cells = walk_in_direction(start_cell, direction, |(row, column)| {
                Ok(!self.is_empty_cell(row, column)?)
            })?;
            Ok(match found_cells.found_cell {
                Some(cell) => cell,
                None => found_cells.previous_cell,
            })
        } else {
            // Neighbour cell is empty     => find FIRST that is NOT empty
            // Neighbour cell is not empty => find LAST  that is NOT empty in sequence
            if self.is_empty_cell(neighbour_cell.0, neighbour_cell.1)? {
                let found_cells = walk_in_direction(start_cell, direction, |(row, column)| {
                    Ok(!self.is_empty_cell(row, column)?)
                })?;
                Ok(match found_cells.found_cell {
                    Some(cell) => cell,
                    None => found_cells.previous_cell,
                })
            } else {
                let found_cells = walk_in_direction(start_cell, direction, |(row, column)| {
                    self.is_empty_cell(row, column)
                })?;
                Ok(found_cells.previous_cell)
            }
        }
    }
}

struct WalkFoundCells {
    /// If cell is found, it contains coordinates of the cell, otherwise None
    found_cell: Option<(i32, i32)>,
    /// Previous cell in chain relative to `found_cell`.
    /// If `found_cell` is None then it's last considered cell.
    previous_cell: (i32, i32),
}

/// Walks in direction until condition is met or boundary reached.
/// Returns tuple `(current_cell, previous_cell)`. `current_cell` is either None or passes predicate
fn walk_in_direction<F>(
    start_cell: (i32, i32),
    direction: NavigationDirection,
    predicate: F,
) -> Result<WalkFoundCells, String>
where
    F: Fn((i32, i32)) -> Result<bool, String>,
{
    let mut previous_cell = start_cell;
    let mut current_cell = step_in_direction(start_cell, direction);
    while let Some(cell) = current_cell {
        if !predicate((cell.0, cell.1))? {
            previous_cell = cell;
            current_cell = step_in_direction(cell, direction);
        } else {
            break;
        }
    }
    Ok(WalkFoundCells {
        found_cell: current_cell,
        previous_cell,
    })
}

/// Returns coordinate of cell in given direction from given cell.
/// Returns `None` if steps over the edge.
fn step_in_direction(
    (row, column): (i32, i32),
    direction: NavigationDirection,
) -> Option<(i32, i32)> {
    if (row == 1 && direction == NavigationDirection::Up)
        || (row == LAST_ROW && direction == NavigationDirection::Down)
        || (column == 1 && direction == NavigationDirection::Left)
        || (column == LAST_COLUMN && direction == NavigationDirection::Right)
    {
        return None;
    }

    Some(match direction {
        NavigationDirection::Left => (row, column - 1),
        NavigationDirection::Right => (row, column + 1),
        NavigationDirection::Up => (row - 1, column),
        NavigationDirection::Down => (row + 1, column),
    })
}
