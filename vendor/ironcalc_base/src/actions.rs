use crate::data_table::INPUT_LOST;
use crate::line_edit::{Axis, LineEdit};
use crate::model::Model;
use crate::types::Cell;

impl<'a> Model<'a> {
    // `cell` with `formula`, given as written there. Nothing is written in the sheet.
    pub(crate) fn cell_with_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: Option<&str>,
        mut cell: Cell,
    ) -> Result<Cell, String> {
        if let Some(formula) = formula {
            let text = formula.strip_prefix('=').unwrap_or(formula);
            let (index, _) = self.store_formula(sheet, row, column, text)?;
            cell.set_formula(index);
            let (node, _) = &self.parsed_formulas[sheet as usize][index as usize];
            if cell.loses_data_table_input(row, column, node) {
                return Err(INPUT_LOST.to_string());
            }
        }
        Ok(cell)
    }

    // Returns the cell as written; a spill cell has no `formula` of its own.
    pub(crate) fn place_cached_cell(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: Option<&str>,
        cell: Cell,
    ) -> Result<Cell, String> {
        let cell = self.cell_with_formula(sheet, row, column, formula, cell)?;
        self.workbook
            .worksheet_mut(sheet)?
            .update_cell(row, column, cell.clone())?;
        Ok(cell)
    }

    /// Inserts one or more new columns into the model at the specified index.
    ///
    /// This method shifts existing columns to the right to make space for the new columns.
    ///
    /// # Arguments
    ///
    /// * `sheet` - The sheet number to retrieve columns from.
    /// * `column` - The index at which the new columns should be inserted.
    /// * `column_count` - The number of columns to insert.
    pub fn insert_columns(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
    ) -> Result<(), String> {
        self.edit_lines(&LineEdit::insert(sheet, Axis::Column, column, column_count))?;
        Ok(())
    }

    /// Deletes one or more columns from the model starting at the specified index.
    ///
    /// # Arguments
    ///
    /// * `sheet` - The sheet number to retrieve columns from.
    /// * `column` - The index of the first column to delete.
    /// * `count` - The number of columns to delete.
    pub fn delete_columns(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
    ) -> Result<(), String> {
        self.edit_lines(&LineEdit::delete(sheet, Axis::Column, column, column_count))?;
        Ok(())
    }

    /// Inserts one or more new rows into the model at the specified index.
    ///
    /// # Arguments
    ///
    /// * `sheet` - The sheet number to retrieve columns from.
    /// * `row` - The index at which the new rows should be inserted.
    /// * `row_count` - The number of rows to insert.
    pub fn insert_rows(&mut self, sheet: u32, row: i32, row_count: i32) -> Result<(), String> {
        self.edit_lines(&LineEdit::insert(sheet, Axis::Row, row, row_count))?;
        Ok(())
    }

    /// Deletes one or more rows from the model starting at the specified index.
    ///
    /// # Arguments
    ///
    /// * `sheet` - The sheet number to retrieve columns from.
    /// * `row` - The index of the first row to delete.
    /// * `row_count` - The number of rows to delete.
    pub fn delete_rows(&mut self, sheet: u32, row: i32, row_count: i32) -> Result<(), String> {
        self.edit_lines(&LineEdit::delete(sheet, Axis::Row, row, row_count))?;
        Ok(())
    }

    /// Moves a group of columns [column, column+column_count-1] by delta positions.
    /// CSE array formulas fully within the moved group are preserved as arrays.
    /// Displaces cells due to a move column action
    /// from initial_column to target_column = initial_column + column_delta
    /// References will be updated following:
    /// Cell references:
    ///    * All cell references to initial_column will go to target_column
    ///    * All cell references to columns in between (initial_column, target_column] will be displaced one to the left
    ///    * All other cell references are left unchanged
    ///      Ranges. This is the tricky bit:
    ///    * Column is one of the extremes of the range. The new extreme would be target_column.
    ///      Range is then normalized
    ///    * Any other case, range is left unchanged.
    ///      NOTE: This moves the data and column styles along with the formulas
    pub fn move_columns_action(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
        delta: i32,
    ) -> Result<(), String> {
        if column_count <= 0 || delta == 0 {
            return Ok(());
        }
        self.edit_lines(&LineEdit::block(
            sheet,
            Axis::Column,
            column,
            column_count,
            delta,
        ))?;
        Ok(())
    }

    /// Displaces cells due to a move row action
    /// from initial_row to target_row = initial_row + row_delta
    /// References will be updated following the same rules as move_column_action
    /// NOTE: This moves the data and row styles along with the formulas
    /// Moves a group of rows [row, row+row_count-1] by delta positions.
    /// CSE array formulas fully within the moved group are preserved as arrays.
    pub fn move_rows_action(
        &mut self,
        sheet: u32,
        row: i32,
        row_count: i32,
        delta: i32,
    ) -> Result<(), String> {
        if row_count <= 0 || delta == 0 {
            return Ok(());
        }
        self.edit_lines(&LineEdit::block(sheet, Axis::Row, row, row_count, delta))?;
        Ok(())
    }
}
