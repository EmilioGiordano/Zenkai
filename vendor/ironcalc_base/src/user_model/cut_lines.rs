//! What a cut of whole rows or columns does besides moving their cells: everything the lines it
//! lands on held is gone, and their sizes and formats are those of the lines that moved.

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::types::Area,
    types::{Col, Row},
    user_model::history::{Diff, KeptCell},
    UserModel,
};

impl UserModel<'_> {
    // Removes the cells of `area`, with their formats. It reads the cells there are, not every
    // address. The caller has checked that no array formula reaches out of `area`.
    pub(super) fn remove_cells_of(
        &mut self,
        area: &Area,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        diff_list.extend(self.cached_array_restores(area)?);
        let worksheet = self.model.workbook.worksheet_mut(area.sheet)?;
        let last = (area.row + area.height - 1, area.column + area.width - 1);
        let old_cells: Vec<KeptCell> = worksheet
            .sheet_data
            .iter_between((area.row, area.column), last)
            .map(|(row, column, cell)| KeptCell {
                row,
                column,
                cell: cell.clone(),
            })
            .collect();
        if old_cells.is_empty() {
            return Ok(());
        }
        worksheet.remove_cells(&old_cells);
        diff_list.push(Diff::RemoveCells {
            sheet: area.sheet,
            row: area.row,
            column: area.column,
            width: area.width,
            height: area.height,
            old_cells,
        });
        Ok(())
    }

    pub(super) fn put_back_cells(
        &mut self,
        sheet: u32,
        old_cells: &[KeptCell],
    ) -> Result<(), String> {
        for kept in old_cells {
            if kept.cell.spill_anchor().is_some() {
                self.spill_cells_put_back
                    .push((sheet, kept.row, kept.column));
            }
            self.model.workbook.worksheet_mut(sheet)?.update_cell(
                kept.row,
                kept.column,
                kept.cell.clone(),
            )?;
        }
        Ok(())
    }

    // The lines left behind get the default size and no format. Whether a line is hidden stays
    // with its place.
    pub(super) fn move_line_formats(
        &mut self,
        moved: &Area,
        landing: &Area,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let source = self.model.workbook.worksheet(moved.sheet)?;
        if moved.height == LAST_ROW {
            let columns = source.column_entries(moved.column, moved.width);
            let bare = vec![None; columns.len()];
            self.give_columns(moved.sheet, moved.column, &bare, diff_list)?;
            self.give_columns(landing.sheet, landing.column, &columns, diff_list)?;
        }
        let source = self.model.workbook.worksheet(moved.sheet)?;
        if moved.width == LAST_COLUMN {
            let rows = source.row_entries_among(moved.row, moved.height);
            self.give_rows((moved.sheet, moved.row, moved.height), &[], diff_list)?;
            self.give_rows(
                (landing.sheet, landing.row, landing.height),
                &rows,
                diff_list,
            )?;
        }
        Ok(())
    }

    fn give_columns(
        &mut self,
        sheet: u32,
        first: i32,
        entries: &[Option<Col>],
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        if let Some(new) = worksheet.plan_columns_given(first, entries) {
            let old = std::mem::replace(&mut worksheet.cols, new.clone());
            diff_list.push(Diff::SetColumnEntries { sheet, old, new });
        }
        Ok(())
    }

    fn give_rows(
        &mut self,
        (sheet, first, count): (u32, i32, i32),
        entries: &[(i32, Row)],
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        let changes = worksheet.plan_rows_given(first, count, entries);
        if !changes.is_empty() {
            worksheet.apply_row_changes(&changes, false);
            diff_list.push(Diff::SetRowEntries { sheet, changes });
        }
        Ok(())
    }
}
