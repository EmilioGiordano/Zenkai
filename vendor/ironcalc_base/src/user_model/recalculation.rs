use crate::{
    expressions::types::Area,
    model::Model,
    types::Cell,
    user_model::{
        history::{Diff, DiffList},
        remove_duplicates::{changed_cells, reordered_changed_cells},
    },
};

pub(crate) enum PendingRecalculation {
    Cells(Vec<(u32, i32, i32)>),
    // The cells, and every conditional formatting rule: rules were added, removed or
    // changed, which changes no cell value.
    CellsAndRules(Vec<(u32, i32, i32)>),
    Workbook,
}

impl PendingRecalculation {
    pub(crate) fn nothing() -> PendingRecalculation {
        PendingRecalculation::Cells(Vec::new())
    }

    fn cells_mut(&mut self) -> Option<&mut Vec<(u32, i32, i32)>> {
        match self {
            PendingRecalculation::Cells(cells) | PendingRecalculation::CellsAndRules(cells) => {
                Some(cells)
            }
            PendingRecalculation::Workbook => None,
        }
    }

    fn add_rules(&mut self) {
        if let PendingRecalculation::Cells(cells) = self {
            *self = PendingRecalculation::CellsAndRules(std::mem::take(cells));
        }
    }

    pub(crate) fn add_area(&mut self, area: &Area) {
        if let Some(cells) = self.cells_mut() {
            for row in area.row..area.row.saturating_add(area.height) {
                for column in area.column..area.column.saturating_add(area.width) {
                    cells.push((area.sheet, row, column));
                }
            }
        }
    }

    fn add_cleared(&mut self, sheet: u32, row: i32, column: i32, old: &[Vec<Option<Cell>>]) {
        if let Some(cells) = self.cells_mut() {
            for (row, old_row) in (row..).zip(old) {
                for (column, old_cell) in (column..).zip(old_row) {
                    if old_cell.is_some() {
                        cells.push((sheet, row, column));
                    }
                }
            }
        }
    }

    // SUBTOTAL skips hidden rows, so hiding or showing one changes what reads its cells.
    fn add_row(&mut self, model: &Model, sheet: u32, row: i32) {
        let Ok(worksheet) = model.workbook.worksheet(sheet) else {
            *self = PendingRecalculation::Workbook;
            return;
        };
        if let Some(cells) = self.cells_mut() {
            cells.extend(
                worksheet
                    .sheet_data
                    .row_columns(row)
                    .map(|column| (sheet, row, column)),
            );
        }
    }

    // The same cells change whether `diff_list` is applied or undone.
    pub(crate) fn add(&mut self, diff_list: &DiffList, model: &Model) {
        for diff in diff_list {
            match diff {
                Diff::SetCellValue {
                    sheet, row, column, ..
                }
                | Diff::SetCell {
                    sheet, row, column, ..
                } => {
                    if let Some(cells) = self.cells_mut() {
                        cells.push((*sheet, *row, *column));
                    }
                }
                Diff::FillFormula {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    ..
                } => self.add_area(&Area {
                    sheet: *sheet,
                    row: *row,
                    column: *column,
                    width: *width,
                    height: *height,
                }),
                Diff::RangeClearContents {
                    sheet,
                    row,
                    column,
                    old_value,
                    ..
                }
                | Diff::RangeClearAll {
                    sheet,
                    row,
                    column,
                    old_value,
                    ..
                } => self.add_cleared(*sheet, *row, *column, old_value),
                Diff::RemoveDuplicateRows {
                    sheet,
                    removed_rows,
                    old_cells,
                    ..
                } => {
                    if let Some(cells) = self.cells_mut() {
                        cells.extend(changed_cells(*sheet, removed_rows, old_cells));
                    }
                }
                Diff::ReorderRows {
                    sheet,
                    moves,
                    old_cells,
                    ..
                } => {
                    if let Some(cells) = self.cells_mut() {
                        cells.extend(reordered_changed_cells(*sheet, moves, old_cells));
                    }
                }
                Diff::SetRowHidden { sheet, row, .. } => self.add_row(model, *sheet, *row),
                Diff::FlipRowsHidden { sheet, rows, .. } => {
                    for row in rows {
                        self.add_row(model, *sheet, *row);
                    }
                }
                // SUBTOTAL skips a row its filter hides even when it counts rows hidden by
                // hand, so the rows that enter or leave the filter's list change what reads
                // their cells.
                Diff::SetAutoFilter { sheet, flipped, .. } => {
                    for row in &flipped.filtered {
                        self.add_row(model, *sheet, *row);
                    }
                }
                Diff::SetRowEntries { sheet, changes } => {
                    for change in changes.iter().filter(|change| change.changes_visibility()) {
                        self.add_row(model, *sheet, change.row);
                    }
                }
                Diff::CellClearFormatting { .. }
                | Diff::SetCellStyle { .. }
                | Diff::FillStyle { .. }
                | Diff::PaintFormat { .. }
                | Diff::ApplyNamedStyle { .. }
                | Diff::SetColumnWidth { .. }
                | Diff::SetColumnHidden { .. }
                | Diff::SetRowHeight { .. }
                | Diff::SetColumnStyle { .. }
                | Diff::SetRowStyle { .. }
                | Diff::DeleteColumnStyle { .. }
                | Diff::DeleteRowStyle { .. }
                | Diff::SetFrozenRowsCount { .. }
                | Diff::SetFrozenColumnsCount { .. }
                | Diff::SetSheetColor { .. }
                | Diff::SetSheetState { .. }
                | Diff::SetShowGridLines { .. }
                | Diff::SetDefaultSizes { .. }
                | Diff::SetColumnEntries { .. }
                | Diff::SetShowRowColHeaders { .. }
                | Diff::SetTheme { .. }
                | Diff::SetWorkbookName { .. }
                | Diff::CreateNamedStyle { .. }
                | Diff::DeleteNamedStyle { .. }
                | Diff::UpdateNamedStyle { .. } => {}
                Diff::SetArrayValue { .. }
                | Diff::InsertRows { .. }
                | Diff::DeleteRows { .. }
                | Diff::InsertColumns { .. }
                | Diff::DeleteColumns { .. }
                | Diff::MoveColumns { .. }
                | Diff::MoveRows { .. }
                | Diff::NewSheet { .. }
                | Diff::DuplicateSheet { .. }
                | Diff::DeleteSheet { .. }
                | Diff::RenameSheet { .. }
                | Diff::MoveSheet { .. }
                | Diff::CreateDefinedName { .. }
                | Diff::DeleteDefinedName { .. }
                | Diff::UpdateDefinedName { .. }
                | Diff::SetLocale { .. }
                | Diff::SetTimezone { .. } => {
                    *self = PendingRecalculation::Workbook;
                }
                Diff::AddConditionalFormatting { .. }
                | Diff::DeleteConditionalFormatting { .. }
                | Diff::UpdateConditionalFormatting { .. }
                | Diff::SwapConditionalFormattingPriority { .. } => self.add_rules(),
            }
        }
    }
}
