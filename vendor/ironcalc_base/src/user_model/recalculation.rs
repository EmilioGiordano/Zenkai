use crate::{
    cell_areas::{CellArea, MAX_AREAS, MIN_AREA_CELLS},
    expressions::types::Area,
    line_edit::LineEdit,
    types::{Cell, Row},
    user_model::{
        history::Diff,
        remove_duplicates::{changed_cells, reordered_changed_cells},
    },
};

// The most cells kept to evaluate, 24 MB at 12 bytes each and up to twice that while the list
// grows. They only add up while evaluation is paused; past this the workbook is evaluated.
const MAX_PENDING_CELLS: usize = 2_000_000;

#[derive(Clone, Default)]
pub(crate) struct Edits {
    pub(crate) cells: Vec<(u32, i32, i32)>,
    // Filled with one formula or the ones of a block, or emptied of them. At most `MAX_AREAS`.
    pub(crate) areas: Vec<CellArea>,
    // Hiding or showing a row changes no cell, only what SUBTOTAL gives over its sheet, so
    // the sheet is kept instead of every cell of the row.
    pub(crate) sheets_with_rows_shown_or_hidden: Vec<u32>,
}

impl Edits {
    pub(crate) fn has_no_cell(&self) -> bool {
        self.cells.is_empty() && self.areas.is_empty()
    }

    pub(crate) fn count(&self) -> usize {
        self.cells.len() + self.areas.iter().map(CellArea::count).sum::<usize>()
    }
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
                if edits.has_no_cell() && edits.sheets_with_rows_shown_or_hidden.is_empty()
        )
    }

    // No cell value can differ from what the last evaluation left: only rules may be pending.
    pub(crate) fn changes_no_cell(&self) -> bool {
        match self {
            PendingRecalculation::Cells(edits) | PendingRecalculation::CellsAndRules(edits) => {
                edits.has_no_cell() && edits.sheets_with_rows_shown_or_hidden.is_empty()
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

    fn add_rules(&mut self) {
        if let PendingRecalculation::Cells(edits) = self {
            *self = PendingRecalculation::CellsAndRules(std::mem::take(edits));
        }
    }

    pub(crate) fn add_cells(&mut self, edited: impl IntoIterator<Item = (u32, i32, i32)>) {
        let Some(edits) = self.edits_mut() else {
            return;
        };
        let mut room = MAX_PENDING_CELLS.saturating_sub(edits.count());
        for cell in edited {
            if room == 0 {
                *self = PendingRecalculation::Workbook;
                return;
            }
            room -= 1;
            edits.cells.push(cell);
        }
    }

    // The cells of a fill, before or after it.
    fn add_filled(&mut self, area: &Area) {
        let Some(edits) = self.edits_mut() else {
            return;
        };
        match CellArea::of(area) {
            Some(filled)
                if filled.count() >= MIN_AREA_CELLS
                    && edits.areas.len() < MAX_AREAS
                    && filled.count() <= MAX_PENDING_CELLS.saturating_sub(edits.count()) =>
            {
                edits.areas.push(filled);
            }
            _ => self.add_area(area),
        }
    }

    fn add_area(&mut self, area: &Area) {
        let columns = area.column..area.column.saturating_add(area.width);
        self.add_cells(
            (area.row..area.row.saturating_add(area.height))
                .flat_map(|row| columns.clone().map(move |column| (area.sheet, row, column))),
        );
    }

    fn add_cleared(&mut self, sheet: u32, row: i32, column: i32, old: &[Vec<Option<Cell>>]) {
        self.add_cells((row..).zip(old).flat_map(|(row, old_row)| {
            (column..)
                .zip(old_row)
                .filter(|(_, old_cell)| old_cell.is_some())
                .map(move |(column, _)| (sheet, row, column))
        }));
    }

    pub(crate) fn add_rows_shown_or_hidden(&mut self, sheet: u32) {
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
        if let Some(edits) = self.edits_mut() {
            // Part of an area can be gone, or no longer beside the rest.
            for area in std::mem::take(&mut edits.areas) {
                edits.cells.extend(area.cells());
            }
            edits.cells.retain_mut(|(sheet, row, column)| {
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
        }
        self.add_cells(stale);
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
                } => self.add_cells([(*sheet, *row, *column)]),
                Diff::SetCellValues {
                    sheet,
                    cells: entered,
                } => self.add_cells(
                    entered
                        .positions()
                        .map(|(row, column)| (*sheet, row, column)),
                ),
                Diff::SetFormulas { sheet, changes } => self.add_cells(
                    changes
                        .iter()
                        .map(|change| (*sheet, change.row, change.column)),
                ),
                Diff::FillFormula {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    ..
                } => self.add_filled(&Area {
                    sheet: *sheet,
                    row: *row,
                    column: *column,
                    width: *width,
                    height: *height,
                }),
                Diff::RepeatFormulas {
                    sheet,
                    column,
                    row,
                    height,
                    ..
                } => self.add_filled(&Area {
                    sheet: *sheet,
                    row: *row,
                    column: *column,
                    width: 1,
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
                Diff::RemoveCells {
                    sheet, old_cells, ..
                } => self.add_cells(old_cells.iter().map(|kept| (*sheet, kept.row, kept.column))),
                Diff::RemoveDuplicateRows {
                    sheet,
                    removed_rows,
                    old_cells,
                    ..
                } => self.add_cells(changed_cells(*sheet, removed_rows, old_cells)),
                Diff::ReorderRows {
                    sheet,
                    moves,
                    old_cells,
                    ..
                } => self.add_cells(reordered_changed_cells(*sheet, moves, old_cells)),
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
                // SUBTOTAL 1 to 11 count the rows hidden by hand only while no filter is
                // applied. The rows a filter hides or shows have a diff of their own.
                Diff::SetAutoFilter { sheet, frames, .. } => {
                    if frames.start_or_end_filtering() {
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
                | Diff::SetColumnStyles { .. }
                | Diff::SetRowStyle { .. }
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
                | Diff::RenameTableColumns { .. }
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

// Excel hides a row of height 0, and its SUBTOTAL and AGGREGATE may then skip it. The evaluation
// here does not.
fn has_no_height(row: &Option<Row>) -> bool {
    row.as_ref()
        .is_some_and(|row| row.has_height && row.height == 0.0)
}

fn changes_a_height_of_zero(diff: &Diff) -> bool {
    match diff {
        Diff::SetRowHeight {
            new_value,
            old_value,
            ..
        } => (*new_value == 0.0) != has_no_height(old_value),
        Diff::SetRowEntries { changes, .. } => changes
            .iter()
            .any(|change| has_no_height(&change.old) != has_no_height(&change.new)),
        _ => false,
    }
}

/// Whether a step may change what some cell holds or gives, here or in Excel. The edits of whole
/// rows and columns are not told to [PendingRecalculation::add].
pub(crate) fn changes_cells(diff_list: &[Diff]) -> bool {
    let moves_lines = diff_list.iter().any(|diff| {
        matches!(
            diff,
            Diff::InsertRows { .. }
                | Diff::DeleteRows { .. }
                | Diff::InsertColumns { .. }
                | Diff::DeleteColumns { .. }
                | Diff::MoveColumns { .. }
                | Diff::MoveRows { .. }
                | Diff::RestoreFormulas { .. }
                | Diff::RestoreLineLosses { .. }
        )
    });
    let mut pending = PendingRecalculation::nothing();
    pending.add(diff_list);
    moves_lines || !pending.changes_no_cell() || diff_list.iter().any(changes_a_height_of_zero)
}

#[cfg(test)]
mod tests {
    use super::{PendingRecalculation, MAX_PENDING_CELLS};
    use crate::expressions::types::Area;
    use crate::line_edit::{Axis, LineEdit};

    fn is_workbook(pending: &PendingRecalculation) -> bool {
        matches!(pending, PendingRecalculation::Workbook)
    }

    fn full() -> PendingRecalculation {
        let mut pending = PendingRecalculation::nothing();
        pending.add_cells((0..MAX_PENDING_CELLS as i32).map(|cell| (0, cell % 1000 + 1, 1)));
        pending
    }

    #[test]
    fn more_cells_than_are_kept_evaluate_the_workbook() {
        let mut pending = full();
        assert!(!is_workbook(&pending));
        pending.add_cells([]);
        assert!(!is_workbook(&pending));
        pending.add_cells([(0, 1, 1)]);
        assert!(is_workbook(&pending));

        let insert = LineEdit::insert(0, Axis::Row, 1, 1);
        let mut pending = full();
        pending.lines_moved(&insert, Some(Vec::new()));
        assert!(!is_workbook(&pending));
        pending.lines_moved(&insert, Some(vec![(0, 1, 1)]));
        assert!(is_workbook(&pending));
    }

    #[test]
    fn a_whole_sheet_filled_evaluates_the_workbook() {
        let mut pending = PendingRecalculation::nothing();
        pending.add_area(&Area {
            sheet: 0,
            row: 1,
            column: 1,
            width: 16_384,
            height: 1_048_576,
        });
        assert!(is_workbook(&pending));
    }
}
