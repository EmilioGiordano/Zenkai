#![deny(missing_docs)]

use std::collections::HashMap;

use crate::{
    cf_types::ConditionalFormatting,
    constants::COLUMN_WIDTH_FACTOR,
    cut_paste::FormulaChange,
    expressions::types::Area,
    line_edit::{Axis, LineEdit},
    model::KnownFormulas,
    types::Cell,
    UserModel,
};

use crate::user_model::common::selected_sheet_after_move;
use crate::user_model::history::{Diff, DiffList, RemovedFormulas, RowChange};

// How many inputs `diff_list` may enter, a diff of any other kind counting as one.
fn inputs_in(diff_list: &DiffList) -> usize {
    diff_list
        .iter()
        .map(|diff| match diff {
            Diff::SetCellValues { cells, .. } => cells.len(),
            _ => 1,
        })
        .sum()
}

// Whether redoing `diff` leaves the shared formulas of every sheet where they are, except for
// those it stores through the index redo keeps.
fn keeps_shared_formulas(diff: &Diff) -> bool {
    matches!(
        diff,
        Diff::SetCellValue { .. }
            | Diff::SetCellValues { .. }
            | Diff::SetArrayValue { .. }
            | Diff::SetFormulas { .. }
            | Diff::RangeClearContents { .. }
            | Diff::SetCellStyle { .. }
            | Diff::FillStyle { .. }
            | Diff::SetRowEntries { .. }
    )
}

impl<'a> UserModel<'a> {
    // Puts back what a cell held before an input or a filled formula was entered in it.
    pub(super) fn restore_entered(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        old_value: &Option<Cell>,
    ) -> Result<(), String> {
        // If the current cell is a dynamic ArrayFormula anchor, its
        // spill cells are not tracked in the diff (they are created
        // as a side-effect of evaluate()). Clear them now so that
        // after undo evaluate() re-spills into a clean area.
        let spill_dims = self
            .model
            .workbook
            .worksheet(sheet)
            .ok()
            .and_then(|ws| ws.cell(row, column))
            .and_then(Cell::dynamic_range);
        if let Some((w, h)) = spill_dims {
            let ws = self.model.workbook.worksheet_mut(sheet)?;
            for r in row..row + h {
                for c in column..column + w {
                    if r == row && c == column {
                        continue;
                    }
                    if ws.cell(r, c).and_then(Cell::spill_anchor) == Some((row, column)) {
                        let _ = ws.cell_clear_spill(r, c);
                    }
                }
            }
        }
        match old_value {
            Some(value) => {
                if value.spill_anchor().is_some() {
                    self.spill_cells_put_back.push((sheet, row, column));
                }
                self.model.workbook.worksheet_mut(sheet)?.update_cell(
                    row,
                    column,
                    value.clone(),
                )?;
            }
            None => {
                // There was no cell: remove it, so the number format the
                // input gave it (5%, a date) goes too and row and column
                // styles apply again. The spill cells were cleared above.
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .remove_cell(row, column)?;
            }
        }
        Ok(())
    }

    // Removes each of `cells` that is a spill cell for which `is_its_anchor` rejects the cell at
    // its anchor, given with the rows and columns between them, and returns the removed ones.
    pub(super) fn remove_spill_cells_without_anchor(
        &mut self,
        cells: &[(u32, i32, i32)],
        is_its_anchor: impl Fn(&Cell, (i32, i32)) -> bool,
    ) -> Vec<(u32, i32, i32)> {
        let mut removed = Vec::new();
        for &(sheet, row, column) in cells {
            // A sheet that is gone took the cell with it.
            let Ok(worksheet) = self.model.workbook.worksheet_mut(sheet) else {
                continue;
            };
            let Some(anchor) = worksheet.cell(row, column).and_then(Cell::spill_anchor) else {
                continue;
            };
            let offset = (row - anchor.0, column - anchor.1);
            let anchored = worksheet
                .cell(anchor.0, anchor.1)
                .is_some_and(|cell| is_its_anchor(cell, offset));
            if !anchored && worksheet.cell_clear_spill(row, column).is_ok() {
                removed.push((sheet, row, column));
            }
        }
        removed
    }

    pub(super) fn apply_undo_diff_list(
        &mut self,
        diff_list: &DiffList,
    ) -> Result<RemovedFormulas, String> {
        let mut needs_evaluation = false;
        self.model.keeps_circles |= self.model.history_keeps_circles;
        let mut removed = RemovedFormulas::new();
        for (position, diff) in diff_list.iter().enumerate().rev() {
            self.pending_recalculation.add(std::slice::from_ref(diff));
            match diff {
                Diff::SetCellValue {
                    sheet,
                    row,
                    column,
                    new_value: _,
                    old_value,
                } => {
                    needs_evaluation = true;
                    self.restore_entered(*sheet, *row, *column, old_value)?;
                }
                Diff::SetCellValues { sheet, cells } => {
                    needs_evaluation = true;
                    for (row, column, old_value) in cells.old_values().rev() {
                        self.restore_entered(*sheet, row, column, old_value)?;
                    }
                }
                Diff::SetCell {
                    sheet,
                    row,
                    column,
                    new_value: _,
                    old_value,
                } => {
                    needs_evaluation = true;
                    if old_value
                        .as_ref()
                        .as_ref()
                        .and_then(Cell::spill_anchor)
                        .is_some()
                    {
                        self.spill_cells_put_back.push((*sheet, *row, *column));
                    }
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    // What the formula there spills now may reach past what the old one filled.
                    if let Some((width, height)) = worksheet
                        .cell(*row, *column)
                        .filter(|cell| !cell.is_cached_value())
                        .and_then(Cell::dynamic_range)
                        .filter(|size| *size != (1, 1))
                    {
                        self.spill_cells_put_back
                            .extend((*row..*row + height).flat_map(|row| {
                                (*column..*column + width).map(move |column| (*sheet, row, column))
                            }));
                    }
                    match old_value.as_ref() {
                        Some(cell) => worksheet.update_cell(*row, *column, cell.clone())?,
                        None => worksheet.remove_cell(*row, *column)?,
                    }
                }
                Diff::FillFormula {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_cells,
                    ..
                } => {
                    needs_evaluation = true;
                    self.restore_cells(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        old_cells,
                    )?;
                }
                Diff::RepeatFormulas {
                    sheet,
                    column,
                    row,
                    height,
                    old_cells,
                    ..
                } => {
                    needs_evaluation = true;
                    self.restore_cells(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: 1,
                            height: *height,
                        },
                        old_cells,
                    )?;
                }
                Diff::RemoveCells {
                    sheet, old_cells, ..
                } => {
                    needs_evaluation = true;
                    self.put_back_cells(*sheet, old_cells)?;
                }
                Diff::RemoveDuplicateRows {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_cells,
                    empty_rows,
                    ..
                } => {
                    needs_evaluation = true;
                    self.restore_rows(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        old_cells,
                        empty_rows,
                    )?;
                }
                Diff::ReorderRows {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    moves,
                    old_cells,
                    empty_rows,
                } => {
                    needs_evaluation = true;
                    self.restore_rows_in(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        moves.iter().map(|(_, target)| *target),
                        old_cells,
                        empty_rows,
                    )?;
                }
                Diff::FillStyle {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_styles,
                    ..
                } => {
                    self.restore_styles(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        old_styles,
                    )?;
                }
                Diff::PaintFormat {
                    sheet,
                    old_cols,
                    row_changes,
                    cell_changes,
                    ..
                } => {
                    self.apply_paint_format(
                        *sheet,
                        old_cols.as_deref(),
                        row_changes,
                        cell_changes,
                        true,
                    )?;
                }
                Diff::SetArrayValue {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    new_value: _,
                    old_values,
                } => {
                    needs_evaluation = true;
                    // Put back the cells that existed and remove the ones that did not, so
                    // the style the formula gave them goes too and row and column styles apply again.
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    for (r, row_vals) in (*row..*row + *height).zip(old_values) {
                        for (c, cell) in (*column..*column + *width).zip(row_vals) {
                            match cell {
                                Some(cell) => ws.update_cell(r, c, cell.clone())?,
                                None => ws.remove_cell(r, c)?,
                            }
                        }
                    }
                }
                Diff::SetColumnWidth {
                    sheet,
                    column,
                    new_value: _,
                    old_value,
                } => self
                    .model
                    .workbook
                    .worksheet_mut(*sheet)?
                    .restore_column_width(*column, old_value.as_ref())?,
                Diff::SetColumnHidden {
                    sheet,
                    column,
                    new_value: _,
                    old_value,
                } => {
                    self.model.set_column_hidden(*sheet, *column, *old_value)?;
                }
                Diff::SetRowHidden {
                    sheet,
                    row,
                    new_value: _,
                    old_value,
                } => {
                    needs_evaluation = true;
                    self.model.set_row_hidden(*sheet, *row, *old_value)?;
                }
                Diff::SetRowHeight {
                    sheet,
                    row,
                    new_value: _,
                    old_value,
                } => self
                    .model
                    .workbook
                    .worksheet_mut(*sheet)?
                    .restore_row_height(*row, old_value.as_ref())?,
                Diff::RangeClearContents {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value,
                } => {
                    needs_evaluation = true;
                    for r in *row..*row + *height {
                        for c in *column..*column + *width {
                            let row_index = (r - *row) as usize;
                            let col_index = (c - *column) as usize;
                            if let Some(value) = old_value[row_index][col_index].clone() {
                                if value.spill_anchor().is_some() {
                                    self.spill_cells_put_back.push((*sheet, r, c));
                                }
                                self.model
                                    .workbook
                                    .worksheet_mut(*sheet)?
                                    .update_cell(r, c, value)?;
                            }
                        }
                    }
                }
                Diff::RangeClearAll {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value,
                    old_style,
                } => {
                    needs_evaluation = true;
                    for r in *row..*row + *height {
                        for c in *column..*column + *width {
                            let row_index = (r - *row) as usize;
                            let col_index = (c - *column) as usize;
                            if let Some(value) = old_value[row_index][col_index].clone() {
                                if value.spill_anchor().is_some() {
                                    self.spill_cells_put_back.push((*sheet, r, c));
                                }
                                self.model
                                    .workbook
                                    .worksheet_mut(*sheet)?
                                    .update_cell(r, c, value)?;
                                let style = &old_style[row_index][col_index];
                                self.model.set_cell_style(*sheet, r, c, style)?;
                            }
                        }
                    }
                }
                Diff::SetCellStyle {
                    sheet,
                    row,
                    column,
                    old_value,
                    new_value: _,
                }
                | Diff::ApplyNamedStyle {
                    sheet,
                    row,
                    column,
                    old_value,
                    name: _,
                }
                | Diff::CellClearFormatting {
                    sheet,
                    row,
                    column,
                    old_style: old_value,
                } => {
                    if let Some(old_style) = old_value.as_ref() {
                        self.model
                            .set_cell_style(*sheet, *row, *column, old_style)?;
                    } else {
                        // The cell had no explicit style before this operation.
                        // If it still holds formula/value content, only give it back the
                        // style of its row or column and never touch content.
                        // If it is truly empty, remove it from sheet_data so that
                        // row/column styles are inherited again.
                        let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                        let has_content = worksheet
                            .cell(*row, *column)
                            .is_some_and(|cell| !matches!(cell, Cell::EmptyCell { .. }));
                        if has_content {
                            let line_style = worksheet.get_row_column_style(*row, *column);
                            worksheet.set_cell_style(*row, *column, line_style)?;
                        } else {
                            worksheet.remove_cell(*row, *column)?;
                        }
                    }
                }
                Diff::InsertRows {
                    sheet, row, count, ..
                } => {
                    self.shift_lines(&LineEdit::delete(*sheet, Axis::Row, *row, *count))?;
                    needs_evaluation = true;
                }
                Diff::DeleteRows {
                    sheet,
                    row,
                    count: _,
                    old_data,
                } => {
                    needs_evaluation = true;
                    let count = old_data.len() as i32;
                    self.shift_lines(&LineEdit::insert(*sheet, Axis::Row, *row, count))?;
                    self.pending_recalculation
                        .add_cells((*row..).zip(old_data).flat_map(|(row, row_data)| {
                            let columns = row_data.data.iter().map(|(column, _)| *column);
                            columns.map(move |column| (*sheet, row, column))
                        }));
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    for (i, row_data) in old_data.iter().enumerate() {
                        if !row_data.stored {
                            continue;
                        }
                        let r = *row + i as i32;
                        worksheet.sheet_data.insert_row(
                            r,
                            row_data.data.iter().map(|(c, cell)| (*c, cell.clone())),
                        );
                    }
                    worksheet.insert_row_entries(
                        old_data
                            .iter()
                            .filter_map(|row_data| row_data.row.clone())
                            .collect(),
                    );
                }
                Diff::InsertColumns {
                    sheet,
                    column,
                    count,
                } => {
                    self.shift_lines(&LineEdit::delete(*sheet, Axis::Column, *column, *count))?;
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    worksheet.sheet_data.give_room_back();
                    needs_evaluation = true;
                }
                Diff::DeleteColumns {
                    sheet,
                    column,
                    count: _,
                    old_data,
                } => {
                    needs_evaluation = true;
                    let count = old_data.len() as i32;
                    self.shift_lines(&LineEdit::insert(*sheet, Axis::Column, *column, count))?;
                    self.pending_recalculation
                        .add_cells((*column..).zip(old_data).flat_map(|(column, column_data)| {
                            let rows = column_data.data.keys();
                            rows.map(move |row| (*sheet, *row, column))
                        }));
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    for (i, col_data) in old_data.iter().enumerate() {
                        let c = *column + i as i32;
                        for (row, cell) in &col_data.data {
                            worksheet.update_cell(*row, c, cell.clone())?;
                        }
                        if let Some(col) = &col_data.column {
                            let width = col.width * COLUMN_WIDTH_FACTOR;
                            let style = col.style;
                            let hidden = col.hidden;
                            worksheet.set_column_width_and_style(c, width, hidden, style)?;
                        }
                    }
                }
                Diff::SetFrozenRowsCount {
                    sheet,
                    new_value: _,
                    old_value,
                } => self.model.set_frozen_rows(*sheet, *old_value)?,
                Diff::SetFrozenColumnsCount {
                    sheet,
                    new_value: _,
                    old_value,
                } => self.model.set_frozen_columns(*sheet, *old_value)?,
                Diff::NewSheet { index, .. } => {
                    let worksheet = self.model.workbook.worksheet(*index)?;
                    removed.push((position, worksheet.shared_formulas.clone()));
                    self.model.remove_added_sheet(*index)?;
                    if *index > 0 {
                        self.set_selected_sheet(*index - 1)?;
                    }
                }
                Diff::DuplicateSheet {
                    source_index,
                    new_index,
                    ..
                } => {
                    needs_evaluation = true;
                    // Remove the defined names that the duplication created
                    // (they are scoped to the copy's sheet_id) before dropping
                    // the worksheet itself.
                    let worksheet = self.model.workbook.worksheet(*new_index)?;
                    let new_sheet_id = worksheet.sheet_id;
                    removed.push((position, worksheet.shared_formulas.clone()));
                    self.model
                        .workbook
                        .defined_names
                        .retain(|dn| dn.sheet_id != Some(new_sheet_id));
                    self.model.remove_added_sheet(*new_index)?;
                    self.set_selected_sheet(*source_index)?;
                }
                Diff::RenameSheet {
                    index,
                    old_value,
                    new_value: _,
                    losses,
                } => {
                    self.model.restore_sheet_name(*index, old_value, losses)?;
                }
                Diff::RenameTableColumns { renames, losses } => {
                    needs_evaluation = true;
                    self.model.restore_table_columns(renames, losses)?;
                }
                Diff::MoveSheet {
                    sheet_index,
                    new_index,
                    losses,
                } => {
                    // Undo a move by moving the sheet back to its original index.
                    let selected = self.get_selected_sheet();
                    self.model
                        .restore_moved_sheet(*sheet_index, *new_index, losses)?;
                    self.set_selected_sheet(selected_sheet_after_move(
                        selected,
                        *new_index,
                        *sheet_index,
                    ))?;
                }
                Diff::SetSheetColor {
                    index,
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_sheet_color(*index, old_value)?;
                }
                Diff::SetShowGridLines {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_show_grid_lines(*sheet, *old_value)?;
                }
                Diff::SetDefaultSizes {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_default_sizes(*sheet, *old_value)?;
                }
                Diff::SetRowEntries { sheet, changes } => {
                    needs_evaluation |= changes.iter().any(RowChange::changes_visibility);
                    self.model
                        .workbook
                        .worksheet_mut(*sheet)?
                        .apply_row_changes(changes, true);
                }
                Diff::SetColumnEntries { sheet, old, new: _ } => {
                    self.model.workbook.worksheet_mut(*sheet)?.cols = old.clone()
                }
                Diff::SetShowRowColHeaders {
                    sheet,
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_show_row_col_headers(*sheet, *old_value)?;
                }
                Diff::SetAutoFilter {
                    sheet,
                    frames,
                    flipped,
                } => {
                    needs_evaluation = true;
                    let current = self.model.workbook.worksheet(*sheet)?.auto_filter.as_ref();
                    let filter = flipped.applied(frames.before(current), current);
                    self.model.set_auto_filter(*sheet, filter)?;
                }
                Diff::FlipRowsHidden {
                    sheet,
                    rows,
                    created,
                    dropped,
                } => {
                    needs_evaluation = true;
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    worksheet.insert_row_entries(dropped.clone());
                    worksheet.flip_rows_hidden(rows);
                    worksheet.remove_row_entries(created);
                }
                Diff::SetTheme {
                    old_value,
                    new_value: _,
                } => {
                    self.model.workbook.theme = *old_value.clone();
                }
                Diff::CreateDefinedName {
                    name,
                    scope,
                    value: _,
                } => {
                    needs_evaluation = true;
                    self.model.delete_defined_name(name, *scope)?;
                }
                Diff::DeleteDefinedName {
                    name,
                    scope,
                    old_value,
                    old_attributes,
                } => {
                    needs_evaluation = true;
                    self.model
                        .restore_defined_name(name, *scope, old_value, old_attributes)?;
                }
                Diff::UpdateDefinedName {
                    name,
                    scope,
                    old_formula,
                    new_name,
                    new_scope,
                    new_formula: _,
                    renamed,
                } => {
                    needs_evaluation = true;
                    self.model.replace_defined_name(
                        new_name,
                        *new_scope,
                        name,
                        *scope,
                        old_formula.clone(),
                        Some(renamed),
                    )?;
                }
                Diff::SetSheetState {
                    index,
                    old_value,
                    new_value: _,
                } => self.model.set_sheet_state(*index, old_value.clone())?,
                Diff::DeleteSheet {
                    sheet,
                    old_data,
                    names,
                    losses,
                } => {
                    needs_evaluation = true;
                    // The step numbers the sheets left without this one.
                    self.model.put_references_back(losses)?;
                    self.model.give_tables_back(&losses.tables, &old_data.name);
                    // Put back whole, so no field of the sheet can be left behind.
                    let mut worksheet = old_data.as_ref().clone();
                    // A step read from bytes may list them in any order.
                    worksheet.sort_row_entries();
                    self.model
                        .insert_worksheet(*sheet, worksheet, names.clone())?;
                    self.set_selected_sheet(*sheet)?;
                }
                Diff::SetColumnStyles {
                    sheet,
                    first: _,
                    styles: _,
                    old,
                } => self
                    .model
                    .workbook
                    .worksheet_mut(*sheet)?
                    .cols
                    .clone_from(old),
                Diff::SetRowStyle {
                    sheet,
                    row,
                    old_value,
                    new_value: _,
                }
                | Diff::DeleteRowStyle {
                    sheet,
                    row,
                    old_value,
                } => self
                    .model
                    .workbook
                    .worksheet_mut(*sheet)?
                    .restore_row_style(*row, old_value.as_ref()),
                Diff::MoveColumns {
                    sheet,
                    column,
                    column_count,
                    delta,
                } => {
                    self.shift_lines(&LineEdit::block(
                        *sheet,
                        Axis::Column,
                        *column + *delta,
                        *column_count,
                        -*delta,
                    ))?;
                    needs_evaluation = true;
                }
                Diff::MoveRows {
                    sheet,
                    row,
                    row_count,
                    delta,
                } => {
                    self.shift_lines(&LineEdit::block(
                        *sheet,
                        Axis::Row,
                        *row + *delta,
                        *row_count,
                        -*delta,
                    ))?;
                    needs_evaluation = true;
                }
                Diff::RestoreFormulas {
                    formulas, names, ..
                } => {
                    needs_evaluation = true;
                    self.restore_formulas(formulas)?;
                    self.model.restore_names(names)?;
                    self.pending_recalculation.add_cells(
                        formulas
                            .iter()
                            .map(|kept| (kept.sheet, kept.row, kept.column)),
                    );
                }
                Diff::SetFormulas { sheet, changes } => {
                    needs_evaluation = true;
                    self.model
                        .set_formulas(*sheet, changes.iter().map(FormulaChange::undone))?;
                }
                Diff::RestoreLineLosses { sheet, losses } => {
                    needs_evaluation = true;
                    self.model.restore_line_losses(*sheet, losses)?;
                    self.pending_recalculation.add_cells(
                        losses
                            .formulas
                            .iter()
                            .map(|lost| (lost.sheet, lost.row, lost.column)),
                    );
                }
                Diff::SetLocale {
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_locale(old_value)?;
                }
                Diff::SetTimezone {
                    old_value,
                    new_value: _,
                } => {
                    self.model.set_timezone(old_value)?;
                }
                Diff::SetWorkbookName {
                    old_value,
                    new_value: _,
                } => {
                    self.model.workbook.name = old_value.clone();
                }
                Diff::CreateNamedStyle {
                    name,
                    style: _,
                    includes: _,
                } => {
                    self.model.workbook.styles.delete_named_style_entry(name)?;
                }
                Diff::DeleteNamedStyle { name, old_xf_id } => {
                    self.model
                        .workbook
                        .styles
                        .add_named_cell_style(name, *old_xf_id)?;
                }
                Diff::UpdateNamedStyle {
                    name,
                    new_name,
                    old_style,
                    new_style: _,
                    old_includes,
                    new_includes: _,
                } => {
                    self.model
                        .update_named_style(new_name, name, old_style, *old_includes)?;
                }
                Diff::AddConditionalFormatting {
                    sheet, priority, ..
                } => {
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(pos) = ws
                        .conditional_formatting
                        .iter()
                        .position(|cf| cf.priority == *priority)
                    {
                        ws.conditional_formatting.remove(pos);
                    }
                    needs_evaluation = true;
                }
                Diff::DeleteConditionalFormatting {
                    sheet,
                    index,
                    old_range,
                    old_rule,
                    old_priority,
                } => {
                    self.model.insert_conditional_formatting_at(
                        *sheet,
                        *index as usize,
                        ConditionalFormatting {
                            range: old_range.clone(),
                            cf_rule: *old_rule.clone(),
                            priority: *old_priority,
                        },
                    )?;
                    needs_evaluation = true;
                }
                Diff::UpdateConditionalFormatting {
                    sheet,
                    index,
                    old_range,
                    old_rule,
                    old_priority,
                    ..
                } => {
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    let i = *index as usize;
                    if i < ws.conditional_formatting.len() {
                        ws.conditional_formatting[i] = ConditionalFormatting {
                            range: old_range.clone(),
                            cf_rule: *old_rule.clone(),
                            priority: *old_priority,
                        };
                    }
                    needs_evaluation = true;
                }
                Diff::SwapConditionalFormattingPriority {
                    sheet,
                    index_a,
                    index_b,
                    priority_a,
                    priority_b,
                } => {
                    // Undo: restore each rule's original priority.
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(cf) = ws.conditional_formatting.get_mut(*index_a as usize) {
                        cf.priority = *priority_a;
                    }
                    if let Some(cf) = ws.conditional_formatting.get_mut(*index_b as usize) {
                        cf.priority = *priority_b;
                    }
                    needs_evaluation = true;
                }
            }
        }
        // An evaluation would take the value of a spill cell whose anchor is gone for content, and
        // only it tells whether an anchor that is there reaches the cell again.
        let put_back = std::mem::take(&mut self.spill_cells_put_back);
        self.remove_spill_cells_without_anchor(&put_back, |anchor, _| {
            matches!(anchor, Cell::ArrayFormula(_))
        });
        self.spill_cells_put_back = put_back;
        if needs_evaluation {
            self.evaluate_if_not_paused();
        }
        Ok(removed)
    }

    /// Applies diff list
    pub(super) fn apply_diff_list(&mut self, diff_list: &DiffList) -> Result<(), String> {
        let mut needs_evaluation = false;
        self.model.keeps_circles |= self.model.history_keeps_circles;
        let mut known: Option<HashMap<u32, KnownFormulas>> =
            KnownFormulas::worth_for(inputs_in(diff_list)).then(HashMap::new);
        for diff in diff_list {
            self.pending_recalculation.add(std::slice::from_ref(diff));
            if !keeps_shared_formulas(diff) {
                if let Some(known) = &mut known {
                    known.clear();
                }
            }
            match diff {
                Diff::SetCellValue {
                    sheet,
                    row,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    needs_evaluation = true;
                    self.model.set_user_input_knowing(
                        *sheet,
                        *row,
                        *column,
                        new_value.to_string(),
                        known.as_mut().map(|known| known.entry(*sheet).or_default()),
                    )?;
                }
                Diff::SetCellValues { sheet, cells } => {
                    needs_evaluation = true;
                    for (row, column, input) in cells.inputs() {
                        self.model.set_user_input_knowing(
                            *sheet,
                            row,
                            column,
                            input.to_string(),
                            known.as_mut().map(|known| known.entry(*sheet).or_default()),
                        )?;
                    }
                }
                Diff::SetCell {
                    sheet,
                    row,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    needs_evaluation = true;
                    self.model.workbook.worksheet_mut(*sheet)?.update_cell(
                        *row,
                        *column,
                        new_value.as_ref().clone(),
                    )?;
                }
                Diff::FillFormula {
                    sheet,
                    source_row,
                    source_column,
                    row,
                    column,
                    width,
                    height,
                    style,
                    old_cells: _,
                } => {
                    needs_evaluation = true;
                    let area = Area {
                        sheet: *sheet,
                        row: *row,
                        column: *column,
                        width: *width,
                        height: *height,
                    };
                    self.fill_formula_again((*source_row, *source_column), &area, *style)?;
                }
                Diff::RepeatFormulas {
                    sheet,
                    column,
                    source_row,
                    source_height,
                    row,
                    height,
                    old_cells: _,
                } => {
                    needs_evaluation = true;
                    let block = |row: i32, height: i32| Area {
                        sheet: *sheet,
                        row,
                        column: *column,
                        width: 1,
                        height,
                    };
                    self.repeat_formulas_again(
                        &block(*source_row, *source_height),
                        &block(*row, *height),
                    )?;
                }
                Diff::RemoveCells {
                    sheet, old_cells, ..
                } => {
                    needs_evaluation = true;
                    self.model
                        .workbook
                        .worksheet_mut(*sheet)?
                        .remove_cells(old_cells);
                }
                Diff::RemoveDuplicateRows {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    removed_rows,
                    ..
                } => {
                    needs_evaluation = true;
                    self.compact_rows(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        removed_rows,
                    )?;
                }
                Diff::ReorderRows {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    moves,
                    ..
                } => {
                    needs_evaluation = true;
                    self.permute_rows(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        moves,
                    )?;
                }
                Diff::FillStyle {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    style_index,
                    old_styles: _,
                } => {
                    self.write_filled_style(
                        *style_index,
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                    )?;
                }
                Diff::PaintFormat {
                    sheet,
                    new_cols,
                    row_changes,
                    cell_changes,
                    ..
                } => {
                    self.apply_paint_format(
                        *sheet,
                        new_cols.as_deref(),
                        row_changes,
                        cell_changes,
                        false,
                    )?;
                }
                Diff::SetArrayValue {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    new_value,
                    old_values: _,
                } => {
                    needs_evaluation = true;
                    self.model.set_user_array_formula_knowing(
                        &Area {
                            sheet: *sheet,
                            row: *row,
                            column: *column,
                            width: *width,
                            height: *height,
                        },
                        new_value,
                        known.as_mut().map(|known| known.entry(*sheet).or_default()),
                    )?;
                }
                Diff::SetColumnWidth {
                    sheet,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_column_width(*sheet, *column, *new_value)?;
                }
                Diff::SetColumnHidden {
                    sheet,
                    column,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_column_hidden(*sheet, *column, *new_value)?;
                }
                Diff::SetRowHidden {
                    sheet,
                    row,
                    new_value,
                    old_value: _,
                } => {
                    needs_evaluation = true;
                    self.model.set_row_hidden(*sheet, *row, *new_value)?;
                }
                Diff::SetRowHeight {
                    sheet,
                    row,
                    new_value,
                    old_value: _,
                } => {
                    self.model.set_row_height(*sheet, *row, *new_value)?;
                }
                Diff::RangeClearContents {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value: _,
                } => {
                    let area = Area {
                        sheet: *sheet,
                        row: *row,
                        column: *column,
                        width: *width,
                        height: *height,
                    };
                    self.model.range_clear_contents(&area)?;
                    needs_evaluation = true;
                }
                Diff::RangeClearAll {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    old_value: _,
                    old_style: _,
                } => {
                    let area = Area {
                        sheet: *sheet,
                        row: *row,
                        column: *column,
                        width: *width,
                        height: *height,
                    };
                    self.model.range_clear_all(&area)?;
                    needs_evaluation = true;
                }
                Diff::SetCellStyle {
                    sheet,
                    row,
                    column,
                    old_value: _,
                    new_value,
                } => self
                    .model
                    .set_cell_style(*sheet, *row, *column, new_value)?,
                Diff::ApplyNamedStyle {
                    sheet,
                    row,
                    column,
                    old_value: _,
                    name,
                } => {
                    // The undo restored the cell's pre-apply format, so the
                    // merge can be replayed against the cell's current state.
                    let current_index = self
                        .model
                        .workbook
                        .worksheet(*sheet)?
                        .get_style(*row, *column);
                    let style_index = self
                        .model
                        .workbook
                        .styles
                        .get_style_index_for_applied_style(name, current_index)?;
                    self.model.workbook.worksheet_mut(*sheet)?.set_cell_style(
                        *row,
                        *column,
                        style_index,
                    )?;
                }
                Diff::InsertRows {
                    sheet,
                    row,
                    count,
                    from_below,
                } => {
                    let edit = LineEdit::insert(*sheet, Axis::Row, *row, *count);
                    self.insert_lines(&edit, from_below)?;
                    needs_evaluation = true;
                }
                Diff::DeleteRows {
                    sheet,
                    row,
                    count,
                    old_data: _,
                } => {
                    self.shift_lines(&LineEdit::delete(*sheet, Axis::Row, *row, *count))?;
                    needs_evaluation = true;
                }
                Diff::InsertColumns {
                    sheet,
                    column,
                    count,
                } => {
                    self.insert_lines(
                        &LineEdit::insert(*sheet, Axis::Column, *column, *count),
                        &[],
                    )?;
                    needs_evaluation = true;
                }
                Diff::DeleteColumns {
                    sheet,
                    column,
                    count,
                    old_data: _,
                } => {
                    self.shift_lines(&LineEdit::delete(*sheet, Axis::Column, *column, *count))?;
                    needs_evaluation = true;
                }
                Diff::SetFrozenRowsCount {
                    sheet,
                    new_value,
                    old_value: _,
                } => self.model.set_frozen_rows(*sheet, *new_value)?,
                Diff::SetFrozenColumnsCount {
                    sheet,
                    new_value,
                    old_value: _,
                } => self.model.set_frozen_columns(*sheet, *new_value)?,
                Diff::DeleteSheet { sheet, .. } => {
                    self.model.delete_sheet(*sheet)?;
                    if *sheet > 0 {
                        self.set_selected_sheet(*sheet - 1)?;
                    }
                }
                Diff::NewSheet {
                    index,
                    name,
                    formulas,
                } => {
                    self.model.insert_sheet(name, *index, None)?;
                    self.model.number_formulas_as(*index, formulas)?;
                    self.set_selected_sheet(*index)?;
                }
                Diff::DuplicateSheet {
                    source_index,
                    new_index,
                    formulas,
                } => {
                    needs_evaluation = true;
                    // `duplicate_sheet` is deterministic given the workbook
                    // state, so re-running it reproduces the same copy, but for
                    // the numbers of its shared formulas.
                    self.model.duplicate_sheet(*source_index)?;
                    self.model.number_formulas_as(*new_index, formulas)?;
                    self.set_selected_sheet(*new_index)?;
                }
                Diff::RenameSheet {
                    index,
                    old_value: _,
                    new_value,
                    losses: _,
                } => {
                    self.model.rename_sheet_by_index(*index, new_value)?;
                }
                Diff::RenameTableColumns { renames, losses: _ } => {
                    needs_evaluation = true;
                    self.model.rename_table_columns(renames);
                }
                Diff::MoveSheet {
                    sheet_index,
                    new_index,
                    losses: _,
                } => {
                    let selected = self.get_selected_sheet();
                    self.model.move_sheet(*sheet_index, *new_index)?;
                    self.set_selected_sheet(selected_sheet_after_move(
                        selected,
                        *sheet_index,
                        *new_index,
                    ))?;
                }
                Diff::SetSheetColor {
                    index,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_sheet_color(*index, new_value)?;
                }
                Diff::SetShowGridLines {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_show_grid_lines(*sheet, *new_value)?;
                }
                Diff::SetDefaultSizes {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_default_sizes(*sheet, *new_value)?;
                }
                Diff::SetRowEntries { sheet, changes } => {
                    needs_evaluation |= changes.iter().any(RowChange::changes_visibility);
                    self.model
                        .workbook
                        .worksheet_mut(*sheet)?
                        .apply_row_changes(changes, false);
                }
                Diff::SetColumnEntries { sheet, old: _, new } => {
                    self.model.workbook.worksheet_mut(*sheet)?.cols = new.clone()
                }
                Diff::SetShowRowColHeaders {
                    sheet,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_show_row_col_headers(*sheet, *new_value)?;
                }
                Diff::SetAutoFilter {
                    sheet,
                    frames,
                    flipped,
                } => {
                    needs_evaluation = true;
                    let current = self.model.workbook.worksheet(*sheet)?.auto_filter.as_ref();
                    let filter = flipped.applied(frames.after(current), current);
                    self.model.set_auto_filter(*sheet, filter)?;
                }
                Diff::FlipRowsHidden {
                    sheet,
                    rows,
                    created,
                    dropped,
                } => {
                    needs_evaluation = true;
                    let worksheet = self.model.workbook.worksheet_mut(*sheet)?;
                    worksheet.add_default_rows(created);
                    worksheet.flip_rows_hidden(rows);
                    let dropped: Vec<i32> = dropped.iter().map(|row| row.r).collect();
                    worksheet.remove_row_entries(&dropped);
                }
                Diff::SetTheme {
                    old_value: _,
                    new_value,
                } => {
                    self.model.workbook.theme = *new_value.clone();
                }
                Diff::CreateDefinedName { name, scope, value } => {
                    needs_evaluation = true;
                    self.model.restore_defined_name(name, *scope, value, &[])?;
                }
                Diff::DeleteDefinedName {
                    name,
                    scope,
                    old_value: _,
                    old_attributes: _,
                } => {
                    needs_evaluation = true;
                    self.model.delete_defined_name(name, *scope)?;
                }
                Diff::UpdateDefinedName {
                    name,
                    scope,
                    old_formula: _,
                    new_name,
                    new_scope,
                    new_formula,
                    renamed: _,
                } => {
                    needs_evaluation = true;
                    self.model.replace_defined_name(
                        name,
                        *scope,
                        new_name,
                        *new_scope,
                        new_formula.clone(),
                        None,
                    )?;
                }
                Diff::SetSheetState {
                    index,
                    old_value: _,
                    new_value,
                } => self.model.set_sheet_state(*index, new_value.clone())?,
                Diff::CellClearFormatting {
                    sheet,
                    row,
                    column,
                    old_style: _,
                } => {
                    self.model
                        .workbook
                        .worksheet_mut(*sheet)?
                        .set_cell_style(*row, *column, 0)?;
                }
                Diff::SetColumnStyles {
                    sheet,
                    first,
                    styles,
                    old: _,
                } => {
                    self.apply_column_styles(*sheet, *first, styles)?;
                }
                Diff::SetRowStyle {
                    sheet,
                    row,
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_row_style(*sheet, *row, new_value)?;
                }
                Diff::DeleteRowStyle {
                    sheet,
                    row,
                    old_value: _,
                } => {
                    self.model.delete_row_style(*sheet, *row)?;
                }
                Diff::MoveColumns {
                    sheet,
                    column,
                    column_count,
                    delta,
                } => {
                    self.shift_lines(&LineEdit::block(
                        *sheet,
                        Axis::Column,
                        *column,
                        *column_count,
                        *delta,
                    ))?;
                    needs_evaluation = true;
                }
                Diff::MoveRows {
                    sheet,
                    row,
                    row_count,
                    delta,
                } => {
                    self.shift_lines(&LineEdit::block(
                        *sheet,
                        Axis::Row,
                        *row,
                        *row_count,
                        *delta,
                    ))?;
                    needs_evaluation = true;
                }
                Diff::RestoreFormulas { table_moves, .. } => {
                    self.model.table_moves = table_moves.clone();
                }
                Diff::SetFormulas { sheet, changes } => {
                    needs_evaluation = true;
                    self.model
                        .set_formulas(*sheet, changes.iter().map(FormulaChange::redone))?;
                }
                Diff::RestoreLineLosses { .. } => {}
                Diff::SetLocale {
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_locale(new_value)?;
                }
                Diff::SetTimezone {
                    old_value: _,
                    new_value,
                } => {
                    self.model.set_timezone(new_value)?;
                }
                Diff::SetWorkbookName {
                    old_value: _,
                    new_value,
                } => {
                    self.model.workbook.name = new_value.clone();
                }
                Diff::CreateNamedStyle {
                    name,
                    style,
                    includes,
                } => {
                    self.model
                        .workbook
                        .styles
                        .create_named_style(name, style, *includes)?;
                }
                Diff::DeleteNamedStyle { name, old_xf_id: _ } => {
                    self.model.workbook.styles.delete_named_style_entry(name)?;
                }
                Diff::UpdateNamedStyle {
                    name,
                    new_name,
                    old_style: _,
                    new_style,
                    old_includes: _,
                    new_includes,
                } => {
                    self.model
                        .update_named_style(name, new_name, new_style, *new_includes)?;
                }
                Diff::AddConditionalFormatting {
                    sheet,
                    range,
                    rule,
                    priority,
                } => {
                    let len = self
                        .model
                        .workbook
                        .worksheet(*sheet)?
                        .conditional_formatting
                        .len();
                    self.model.insert_conditional_formatting_at(
                        *sheet,
                        len,
                        ConditionalFormatting {
                            range: range.clone(),
                            cf_rule: *rule.clone(),
                            priority: *priority,
                        },
                    )?;
                    needs_evaluation = true;
                }
                Diff::DeleteConditionalFormatting { sheet, index, .. } => {
                    self.model
                        .delete_conditional_formatting(*sheet, *index as usize)?;
                    needs_evaluation = true;
                }
                Diff::UpdateConditionalFormatting {
                    sheet,
                    index,
                    new_range,
                    new_rule,
                    ..
                } => {
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    let i = *index as usize;
                    if i < ws.conditional_formatting.len() {
                        ws.conditional_formatting[i].range = new_range.clone();
                        ws.conditional_formatting[i].cf_rule = *new_rule.clone();
                    }
                    needs_evaluation = true;
                }
                Diff::SwapConditionalFormattingPriority {
                    sheet,
                    index_a,
                    index_b,
                    priority_a,
                    priority_b,
                } => {
                    // Apply/redo: swap the two priorities.
                    let ws = self.model.workbook.worksheet_mut(*sheet)?;
                    if let Some(cf) = ws.conditional_formatting.get_mut(*index_a as usize) {
                        cf.priority = *priority_b;
                    }
                    if let Some(cf) = ws.conditional_formatting.get_mut(*index_b as usize) {
                        cf.priority = *priority_a;
                    }
                    needs_evaluation = true;
                }
            }
        }

        if needs_evaluation {
            self.evaluate_if_not_paused();
        }
        Ok(())
    }
}
