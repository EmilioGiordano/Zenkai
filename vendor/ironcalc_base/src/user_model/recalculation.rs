use crate::{
    expressions::types::Area,
    line_edit::LineEdit,
    types::Cell,
    user_model::{
        history::Diff,
        remove_duplicates::{changed_cells, reordered_changed_cells},
    },
};

#[derive(Clone, Default)]
pub(crate) struct Edits {
    pub(crate) cells: Vec<(u32, i32, i32)>,
    // Hiding or showing a row changes no cell, only what SUBTOTAL gives over its sheet, so
    // the sheet is kept instead of every cell of the row.
    pub(crate) sheets_with_rows_shown_or_hidden: Vec<u32>,
}

#[derive(Clone)]
pub(crate) enum PendingRecalculation {
    Cells(Edits),
    // The edits, and every conditional formatting rule: rules were added, removed or
    // changed, which changes no cell value.
    CellsAndRules(Edits),
    Workbook,
}

impl PendingRecalculation {
    pub(crate) fn nothing() -> PendingRecalculation {
        PendingRecalculation::Cells(Edits::default())
    }

    pub(crate) fn is_nothing(&self) -> bool {
        matches!(
            self,
            PendingRecalculation::Cells(edits)
                if edits.cells.is_empty() && edits.sheets_with_rows_shown_or_hidden.is_empty()
        )
    }

    // No cell value can differ from what the last evaluation left: only rules may be pending.
    pub(crate) fn changes_no_cell(&self) -> bool {
        match self {
            PendingRecalculation::Cells(edits) | PendingRecalculation::CellsAndRules(edits) => {
                edits.cells.is_empty() && edits.sheets_with_rows_shown_or_hidden.is_empty()
            }
            PendingRecalculation::Workbook => false,
        }
    }

    fn edits_mut(&mut self) -> Option<&mut Edits> {
        match self {
            PendingRecalculation::Cells(edits) | PendingRecalculation::CellsAndRules(edits) => {
                Some(edits)
            }
            PendingRecalculation::Workbook => None,
        }
    }

    fn cells_mut(&mut self) -> Option<&mut Vec<(u32, i32, i32)>> {
        self.edits_mut().map(|edits| &mut edits.cells)
    }

    fn add_rules(&mut self) {
        if let PendingRecalculation::Cells(edits) = self {
            *self = PendingRecalculation::CellsAndRules(std::mem::take(edits));
        }
    }

    pub(crate) fn add_cells(&mut self, edited: Vec<(u32, i32, i32)>) {
        if let Some(cells) = self.cells_mut() {
            cells.extend(edited);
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

    fn add_rows_shown_or_hidden(&mut self, sheet: u32) {
        if let Some(edits) = self.edits_mut() {
            if !edits.sheets_with_rows_shown_or_hidden.contains(&sheet) {
                edits.sheets_with_rows_shown_or_hidden.push(sheet);
            }
        }
    }

    /// After rows or columns were edited, with the cells the edit asks to evaluate or `None` for
    /// all of them. The results of the rules are kept by cell, so every rule goes again.
    pub(crate) fn lines_moved(&mut self, edit: &LineEdit, stale: Option<Vec<(u32, i32, i32)>>) {
        let Some(stale) = stale else {
            *self = PendingRecalculation::Workbook;
            return;
        };
        if let Some(cells) = self.cells_mut() {
            cells.retain_mut(|(sheet, row, column)| {
                if *sheet != edit.sheet {
                    return true;
                }
                match edit.cell(*row, *column) {
                    Some(landed) => {
                        (*row, *column) = landed;
                        true
                    }
                    None => false,
                }
            });
            cells.extend(stale);
        }
        self.add_rules();
    }

    // The same cells change whether `diff_list` is applied or undone. For a list that edits
    // rows or columns that only holds one diff at a time, each added when it is its turn: the
    // others name cells by where they are then.
    pub(crate) fn add(&mut self, diff_list: &[Diff]) {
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
                Diff::SetCellValues {
                    sheet,
                    cells: entered,
                } => {
                    if let Some(cells) = self.cells_mut() {
                        cells.extend(
                            entered
                                .positions()
                                .map(|(row, column)| (*sheet, row, column)),
                        );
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
                Diff::SetRowHidden {
                    sheet,
                    new_value,
                    old_value,
                    ..
                } => {
                    if new_value != old_value {
                        self.add_rows_shown_or_hidden(*sheet);
                    }
                }
                Diff::FlipRowsHidden { sheet, .. } => self.add_rows_shown_or_hidden(*sheet),
                // SUBTOTAL skips a row its filter hides even when it counts rows hidden by
                // hand, so rows entering or leaving the filter's list change its result.
                Diff::SetAutoFilter { sheet, flipped, .. } => {
                    if !flipped.filtered.is_empty() {
                        self.add_rows_shown_or_hidden(*sheet);
                    }
                }
                Diff::SetRowEntries { sheet, changes } => {
                    if changes.iter().any(|change| change.changes_visibility()) {
                        self.add_rows_shown_or_hidden(*sheet);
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
                // `lines_moved` is told what each of these leaves to evaluate as it is done, and
                // undo adds the cells it puts back.
                Diff::InsertRows { .. }
                | Diff::DeleteRows { .. }
                | Diff::InsertColumns { .. }
                | Diff::DeleteColumns { .. }
                | Diff::MoveColumns { .. }
                | Diff::MoveRows { .. }
                | Diff::RestoreFormulas { .. }
                | Diff::RestoreLineLosses { .. } => {}
                Diff::SetArrayValue { .. }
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
