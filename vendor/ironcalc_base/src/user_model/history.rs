mod size;

use std::{
    collections::{HashMap, VecDeque},
    mem::size_of,
};

use bitcode::{Decode, Encode};
use size::HeapBytes;

use crate::{
    auto_filter::{FilterFrames, FlippedRows},
    cf_types::CfRule,
    cut_paste::FormulaChange,
    expressions::{parser::structured_reference::TableMoves, types::Area},
    line_edit::{ColumnRenames, LineLosses, LostName},
    name_rename::RenamedTexts,
    sheet_references::SheetLosses,
    types::{
        AutoFilter, Cell, Col, Color, DefaultSizes, Row, SheetState, Style, StyleIncludes, Theme,
        Worksheet,
    },
};

#[derive(Clone, Encode, Decode)]
pub(crate) struct RowData {
    pub(crate) row: Option<Row>,
    // Whether the sheet held the row; it can hold one with no cells.
    pub(crate) stored: bool,
    pub(crate) data: HashMap<i32, Cell>,
}

#[derive(Clone, Encode, Decode)]
pub(crate) struct ColumnData {
    pub(crate) column: Option<Col>,
    pub(crate) data: HashMap<i32, Cell>,
}

/// The style the cells of a filled formula get.
#[derive(Clone, Copy, Encode, Decode)]
pub(crate) enum FilledStyle {
    // Each its own, with the number format the formula inherits.
    OfEachCell,
    // All of them this one.
    Whole(i32),
    // Each its own as it is, but for a quote prefix.
    Kept,
}

/// What the cells of an area held, row by row.
#[derive(Clone, Encode, Decode)]
pub(crate) enum HeldCells {
    // No cell anywhere, as when a formula is filled over a new column of a large sheet.
    Nothing,
    Cells(Vec<Option<Cell>>),
}

// The formula a cell held, in the internal form its sheet stores it in.
#[derive(Clone, Encode, Decode)]
pub(crate) struct KeptFormula {
    pub(crate) sheet: u32,
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) formula: String,
}

// A cell as it was at `row`, `column`.
#[derive(Clone, Encode, Decode)]
pub(crate) struct KeptCell {
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) cell: Cell,
}

// A cell's own style index before and after a format paint; `None` means no cell entry.
#[derive(Clone, Encode, Decode)]
pub(crate) struct CellStyleChange {
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) old: Option<i32>,
    pub(crate) new: Option<i32>,
}

// A row's entry before and after an edit that changes many rows; `None` is no entry.
#[derive(Clone, Encode, Decode)]
pub(crate) struct RowChange {
    pub(crate) row: i32,
    // The first entry that names the row, which is the one IronCalc reads.
    pub(crate) old: Option<Row>,
    pub(crate) new: Option<Row>,
}

impl RowChange {
    // Hiding or showing a row changes what SUBTOTAL reads.
    pub(crate) fn changes_visibility(&self) -> bool {
        let hidden = |row: &Option<Row>| row.as_ref().is_some_and(|row| row.hidden);
        hidden(&self.old) != hidden(&self.new)
    }
}

#[derive(Clone, Encode, Decode)]
struct EnteredCell {
    row: i32,
    column: i32,
    old_value: Option<Cell>,
    // Where the input of this cell ends in the text of them all.
    input_end: usize,
}

// Cells entered one after another. Their inputs share one text, as a string for each would
// take more memory than most inputs do, and copying a step would allocate every one.
#[derive(Clone, Default, Encode, Decode)]
pub(crate) struct EnteredCells {
    cells: Vec<EnteredCell>,
    inputs: String,
}

impl EnteredCells {
    pub(crate) fn push(&mut self, (row, column): (i32, i32), input: &str, old_value: Option<Cell>) {
        self.inputs.push_str(input);
        self.cells.push(EnteredCell {
            row,
            column,
            old_value,
            input_end: self.inputs.len(),
        });
    }

    pub(crate) fn len(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn shrink_to_fit(&mut self) {
        self.cells.shrink_to_fit();
        self.inputs.shrink_to_fit();
    }

    pub(crate) fn positions(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.cells.iter().map(|cell| (cell.row, cell.column))
    }

    pub(crate) fn old_values(
        &self,
    ) -> impl DoubleEndedIterator<Item = (i32, i32, &Option<Cell>)> + '_ {
        self.cells
            .iter()
            .map(|cell| (cell.row, cell.column, &cell.old_value))
    }

    pub(crate) fn inputs(&self) -> impl Iterator<Item = (i32, i32, &str)> + '_ {
        let mut start = 0;
        self.cells.iter().map(move |cell| {
            let input = self.inputs.get(start..cell.input_end).unwrap_or_default();
            start = cell.input_end;
            (cell.row, cell.column, input)
        })
    }
}

#[derive(Clone, Encode, Decode)]
pub(crate) enum Diff {
    // Cell diffs
    SetCellValue {
        sheet: u32,
        row: i32,
        column: i32,
        new_value: String,
        old_value: Box<Option<Cell>>,
    },
    // Many cells of a sheet entered as `SetCellValue` enters one, in order.
    SetCellValues {
        sheet: u32,
        cells: EnteredCells,
    },
    // The formula of the cell at `source_row`, `source_column` written over the area; redo
    // reads it from there again, as the cell is outside the area and unchanged.
    FillFormula {
        sheet: u32,
        source_row: i32,
        source_column: i32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        style: FilledStyle,
        old_cells: HeldCells,
    },
    // The formulas and styles of `source_height` cells of a column from `source_row` down,
    // repeated over `height` others of it from `row` down; redo reads them from there again, as
    // those cells are outside the ones written and unchanged.
    RepeatFormulas {
        sheet: u32,
        column: i32,
        source_row: i32,
        source_height: i32,
        row: i32,
        height: i32,
        old_cells: HeldCells,
    },
    SetArrayValue {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        new_value: String,
        old_values: Vec<Vec<Option<Cell>>>,
    },
    RangeClearContents {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        old_value: Vec<Vec<Option<Cell>>>,
    },
    RangeClearAll {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        old_value: Vec<Vec<Option<Cell>>>,
        old_style: Vec<Vec<Style>>,
    },
    // The cells of an area taken away with their formats, as they were.
    RemoveCells {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        old_cells: Vec<KeptCell>,
    },
    CellClearFormatting {
        sheet: u32,
        row: i32,
        column: i32,
        old_style: Box<Option<Style>>,
    },
    SetCellStyle {
        sheet: u32,
        row: i32,
        column: i32,
        old_value: Box<Option<Style>>,
        new_value: Box<Style>,
    },
    // Unlike `SetCellStyle`, applying a named style is recorded by name so that
    // redo re-links the cell to the style instead of copying its formatting.
    ApplyNamedStyle {
        sheet: u32,
        row: i32,
        column: i32,
        old_value: Box<Option<Style>>,
        name: String,
    },
    // Column and Row diffs
    SetColumnWidth {
        sheet: u32,
        column: i32,
        new_value: f64,
        // The column entry that covered the column, if any; undo restores only its width.
        old_value: Option<Col>,
    },
    SetColumnHidden {
        sheet: u32,
        column: i32,
        new_value: bool,
        old_value: bool,
    },
    SetRowHeight {
        sheet: u32,
        row: i32,
        new_value: f64,
        // The row entry the row had, if any; undo restores only its height.
        old_value: Option<Row>,
    },
    SetRowHidden {
        sheet: u32,
        row: i32,
        new_value: bool,
        old_value: bool,
    },
    // The style each column from `first` on takes, `None` for the default one, and the
    // column entries of the whole sheet before it.
    SetColumnStyles {
        sheet: u32,
        first: i32,
        styles: Vec<Option<Style>>,
        old: Vec<Col>,
    },
    SetRowStyle {
        sheet: u32,
        row: i32,
        // The row entry the row had, if any; undo restores only its style.
        old_value: Option<Row>,
        new_value: Box<Style>,
    },
    DeleteRowStyle {
        sheet: u32,
        row: i32,
        // The row entry the row had, if any; undo restores only its style.
        old_value: Option<Row>,
    },
    InsertRows {
        sheet: u32,
        row: i32,
        count: i32,
        // The columns whose new cells take the format of the row below, for redo.
        from_below: Vec<(i32, i32)>,
    },
    DeleteRows {
        sheet: u32,
        row: i32,
        count: i32,
        old_data: Vec<RowData>,
    },
    InsertColumns {
        sheet: u32,
        column: i32,
        count: i32,
    },
    DeleteColumns {
        sheet: u32,
        column: i32,
        count: i32,
        old_data: Vec<ColumnData>,
    },
    DeleteSheet {
        sheet: u32,
        old_data: Box<Worksheet>,
        names: crate::new_empty::SheetNames,
        losses: Box<SheetLosses>,
    },
    SetFrozenRowsCount {
        sheet: u32,
        new_value: i32,
        old_value: i32,
    },
    SetFrozenColumnsCount {
        sheet: u32,
        new_value: i32,
        old_value: i32,
    },
    NewSheet {
        index: u32,
        name: String,
        /// The shared formulas the sheet held when undo removed it, for redo to number its
        /// formulas as the cells the later steps keep do. Empty until then.
        formulas: Vec<String>,
    },
    DuplicateSheet {
        /// Index of the sheet that was duplicated.
        source_index: u32,
        /// Index of the resulting copy (always `source_index + 1`).
        new_index: u32,
        /// As in `NewSheet`.
        formulas: Vec<String>,
    },
    RenameSheet {
        index: u32,
        old_value: String,
        new_value: String,
        losses: Box<SheetLosses>,
    },
    RenameTableColumns {
        renames: Box<ColumnRenames>,
        losses: Box<SheetLosses>,
    },
    MoveSheet {
        /// Index of the worksheet before the move.
        sheet_index: u32,
        /// Index the worksheet was moved to.
        new_index: u32,
        losses: Box<SheetLosses>,
    },
    SetSheetColor {
        index: u32,
        old_value: Color,
        new_value: Color,
    },
    SetSheetState {
        index: u32,
        old_value: SheetState,
        new_value: SheetState,
    },
    SetShowGridLines {
        sheet: u32,
        old_value: bool,
        new_value: bool,
    },
    SetDefaultSizes {
        sheet: u32,
        old_value: DefaultSizes,
        new_value: DefaultSizes,
    },
    // Many rows given a height or hidden at once.
    SetRowEntries {
        sheet: u32,
        changes: Vec<RowChange>,
    },
    // The sheet's column entries before and after many columns are given a width, hidden or
    // shown at once, whole so that undoing restores them exactly.
    SetColumnEntries {
        sheet: u32,
        old: Vec<Col>,
        new: Vec<Col>,
    },
    SetShowRowColHeaders {
        sheet: u32,
        old_value: bool,
        new_value: bool,
    },
    // Each side without its lists of rows, which `flipped` gives as changes, so a step
    // never stores every hidden row twice, nor the criteria when only the rows change.
    SetAutoFilter {
        sheet: u32,
        frames: FilterFrames,
        flipped: FlippedRows,
    },
    // The rows whose hidden flag the step flips. `created` lists those of them that had no
    // entry and got the one hiding a row gives, which undo removes again; `dropped` the
    // entries of those shown that then said nothing and were taken back, as they stood, which
    // undo gives again.
    FlipRowsHidden {
        sheet: u32,
        rows: Vec<i32>,
        created: Vec<i32>,
        dropped: Vec<Row>,
    },
    SetTheme {
        old_value: Box<Theme>,
        new_value: Box<Theme>,
    },
    CreateDefinedName {
        name: String,
        scope: Option<u32>,
        value: String,
    },
    DeleteDefinedName {
        name: String,
        scope: Option<u32>,
        old_value: String,
        old_attributes: Vec<(String, String)>,
    },
    UpdateDefinedName {
        name: String,
        scope: Option<u32>,
        old_formula: String,
        new_name: String,
        new_scope: Option<u32>,
        new_formula: String,
        renamed: RenamedTexts,
    },
    MoveColumns {
        sheet: u32,
        column: i32,
        column_count: i32,
        delta: i32,
    },
    MoveRows {
        sheet: u32,
        row: i32,
        row_count: i32,
        delta: i32,
    },
    SetLocale {
        old_value: String,
        new_value: String,
    },
    SetWorkbookName {
        old_value: String,
        new_value: String,
    },
    SetTimezone {
        old_value: String,
        new_value: String,
    },
    // Named style diffs
    CreateNamedStyle {
        name: String,
        style: Box<Style>,
        includes: StyleIncludes,
    },
    DeleteNamedStyle {
        name: String,
        old_xf_id: i32,
    },
    UpdateNamedStyle {
        name: String,
        new_name: String,
        old_style: Box<Style>,
        new_style: Box<Style>,
        old_includes: StyleIncludes,
        new_includes: StyleIncludes,
    },
    // Conditional formatting diffs
    AddConditionalFormatting {
        sheet: u32,
        range: String,
        rule: Box<CfRule>,
        priority: u32,
    },
    DeleteConditionalFormatting {
        sheet: u32,
        index: u32,
        old_range: String,
        old_rule: Box<CfRule>,
        old_priority: u32,
    },
    UpdateConditionalFormatting {
        sheet: u32,
        index: u32,
        old_range: String,
        old_rule: Box<CfRule>,
        old_priority: u32,
        new_range: String,
        new_rule: Box<CfRule>,
    },
    /// Swaps the priorities of the two CF rules at `index_a` and `index_b`.
    /// `priority_a`/`priority_b` are their priorities *before* the swap.
    SwapConditionalFormattingPriority {
        sheet: u32,
        index_a: u32,
        index_b: u32,
        priority_a: u32,
        priority_b: u32,
    },
    // The style index of `style_index` written over the area; `old_styles` holds each cell's
    // own style row by row, None where the cell did not exist.
    FillStyle {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        style_index: i32,
        old_styles: Vec<Option<i32>>,
    },
    PaintFormat {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        old_cols: Option<Vec<Col>>,
        new_cols: Option<Vec<Col>>,
        row_changes: Vec<RowChange>,
        cell_changes: Vec<CellStyleChange>,
    },
    // A cell written as it is, such as one keeping a cached value that no input gives back;
    // `None` is no cell.
    SetCell {
        sheet: u32,
        row: i32,
        column: i32,
        new_value: Box<Cell>,
        old_value: Box<Option<Cell>>,
    },
    // The rows of an area that matched an earlier row removed, the rows below moved up
    // within it and the rows freed at its bottom emptied. The area starts at the first
    // removed row; `old_cells` holds its cells as they were and `empty_rows` its rows that
    // were there without a cell. Redo compacts the area again from `removed_rows`.
    RemoveDuplicateRows {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        removed_rows: Vec<i32>,
        old_cells: Vec<KeptCell>,
        empty_rows: Vec<i32>,
    },
    // Rows of an area permuted according to `moves` (`(source, target)`, 1-based, each row
    // that moved). `old_cells` holds the cells of those rows as they were and `empty_rows`
    // those of them that were there without a cell. Redo permutes the area again from `moves`.
    ReorderRows {
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        moves: Vec<(i32, i32)>,
        old_cells: Vec<KeptCell>,
        empty_rows: Vec<i32>,
    },
    // The formulas and names holding a structured reference before a row or column edit.
    // Undoing the edit moves their ranges back but cannot tell which were written as a table,
    // so undo writes these back once the edit is undone. Redo hands the edit the tables it carried.
    RestoreFormulas {
        formulas: Vec<KeptFormula>,
        names: Vec<LostName>,
        table_moves: Option<TableMoves>,
    },
    // What undoing the row or column edit this step precedes does not give back. Redo has
    // nothing to do.
    RestoreLineLosses {
        sheet: u32,
        losses: Box<LineLosses>,
    },
    // The formulas whose references followed the cells a cut moved, each in a cell that keeps
    // everything else it holds.
    SetFormulas {
        sheet: u32,
        changes: Vec<FormulaChange>,
    },
    // FIXME: we are missing SetViewDiffs
}

pub(crate) type DiffList = Vec<Diff>;

/// The shared formulas of each sheet undoing a step removed, with the place in the step of the
/// diff that made the sheet.
pub(crate) type RemovedFormulas = Vec<(usize, Vec<String>)>;

impl Diff {
    /// The step from the sheet's filter `old` to `new`.
    pub(crate) fn auto_filter_set(
        sheet: u32,
        old: Option<&AutoFilter>,
        new: Option<&AutoFilter>,
    ) -> Diff {
        Diff::SetAutoFilter {
            sheet,
            frames: FilterFrames::between(old, new),
            flipped: FlippedRows::between(old, new),
        }
    }

    /// Whether every AutoFilter the diff holds is valid.
    pub(crate) fn filters_are_valid(&self) -> bool {
        match self {
            Diff::SetAutoFilter {
                frames, flipped, ..
            } => frames.are_valid() && flipped.is_valid(),
            Diff::DeleteSheet { old_data, .. } => old_data
                .auto_filter
                .as_ref()
                .is_none_or(AutoFilter::is_valid),
            _ => true,
        }
    }
}

// The indices of the sheets whose rows or columns the list inserts or deletes. A list that
// also adds, removes or moves sheets changes what an index means, so it answers None.
pub(crate) fn sheets_moved(list: &DiffList) -> Option<Vec<u32>> {
    let mut sheets = Vec::new();
    for diff in list {
        match diff {
            Diff::InsertRows { sheet, .. }
            | Diff::DeleteRows { sheet, .. }
            | Diff::InsertColumns { sheet, .. }
            | Diff::DeleteColumns { sheet, .. } => sheets.push(*sheet),
            Diff::NewSheet { .. }
            | Diff::DuplicateSheet { .. }
            | Diff::DeleteSheet { .. }
            | Diff::MoveSheet { .. } => return None,
            _ => {}
        }
    }
    Some(sheets)
}

/// Rows or columns an undo or redo step inserts or deletes. See
/// [crate::UserModel::lines_moved_by_undo].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovedLines {
    /// The index of the sheet
    pub sheet: u32,
    /// Rows, or else columns
    pub rows: bool,
    /// Inserted, or else deleted
    pub inserted: bool,
    /// The first row or column
    pub first: i32,
    /// How many of them
    pub count: i32,
}

// The rows and columns the list inserts or deletes, in its order. `None` when it moves some to
// another place, or when it also adds, removes or moves sheets, so that an index is ambiguous.
pub(crate) fn moved_lines(list: &DiffList) -> Option<Vec<MovedLines>> {
    let mut moved = Vec::new();
    let mut sheets_change = false;
    for diff in list {
        let (sheet, rows, inserted, first, count) = match diff {
            Diff::InsertRows {
                sheet, row, count, ..
            } => (*sheet, true, true, *row, *count),
            Diff::DeleteRows {
                sheet, row, count, ..
            } => (*sheet, true, false, *row, *count),
            Diff::InsertColumns {
                sheet,
                column,
                count,
            } => (*sheet, false, true, *column, *count),
            Diff::DeleteColumns {
                sheet,
                column,
                count,
                ..
            } => (*sheet, false, false, *column, *count),
            Diff::MoveRows { .. } | Diff::MoveColumns { .. } => return None,
            Diff::NewSheet { .. }
            | Diff::DuplicateSheet { .. }
            | Diff::DeleteSheet { .. }
            | Diff::MoveSheet { .. } => {
                sheets_change = true;
                continue;
            }
            _ => continue,
        };
        moved.push(MovedLines {
            sheet,
            rows,
            inserted,
            first,
            count,
        });
    }
    (moved.is_empty() || !sheets_change).then_some(moved)
}

// Whether the list moves whole rows or columns to another place in their sheet.
pub(crate) fn moves_lines(list: &DiffList) -> bool {
    list.iter()
        .any(|diff| matches!(diff, Diff::MoveRows { .. } | Diff::MoveColumns { .. }))
}

/// The cells an undo or redo step can change. See [crate::UserModel::undo_cells].
#[derive(Default)]
pub struct StepCells {
    /// Areas whose cells the step writes, clears or restyles. Clearing a dynamic array
    /// anchor also clears the cells it spills into, which are not listed.
    pub areas: Vec<Area>,
    /// The areas among those whose contents the step writes or clears, with the restyled
    /// ones left out.
    pub content: Vec<Area>,
    /// Sheets whose rows or columns the step inserts, deletes or moves, which can move
    /// any of their cells. Row and column sizes, visibility and styles, panes, grid
    /// lines, sheet colour and state and conditional formatting add, move or remove no
    /// cell and are not listed.
    pub sheets: Vec<u32>,
}

fn cell_area(sheet: u32, row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet,
        row,
        column,
        width,
        height,
    }
}

// `None` when the step adds, removes, renames or reorders sheets, or changes something
// every sheet depends on, such as defined names, styles or the locale.
pub(crate) fn step_cells(diff_list: &[Diff]) -> Option<StepCells> {
    let mut cells = StepCells::default();
    for diff in diff_list {
        match diff {
            Diff::SetCellValue {
                sheet, row, column, ..
            }
            | Diff::SetCell {
                sheet, row, column, ..
            } => {
                cells.areas.push(cell_area(*sheet, *row, *column, 1, 1));
                cells.content.push(cell_area(*sheet, *row, *column, 1, 1));
            }
            Diff::SetCellValues {
                sheet,
                cells: entered,
            } => {
                for (row, column) in entered.positions() {
                    cells.areas.push(cell_area(*sheet, row, column, 1, 1));
                    cells.content.push(cell_area(*sheet, row, column, 1, 1));
                }
            }
            Diff::SetFormulas { sheet, changes } => {
                for change in changes {
                    let area = || cell_area(*sheet, change.row, change.column, 1, 1);
                    cells.areas.push(area());
                    cells.content.push(area());
                }
            }
            Diff::CellClearFormatting {
                sheet, row, column, ..
            }
            | Diff::SetCellStyle {
                sheet, row, column, ..
            }
            | Diff::ApplyNamedStyle {
                sheet, row, column, ..
            } => cells.areas.push(cell_area(*sheet, *row, *column, 1, 1)),
            Diff::SetArrayValue {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::FillFormula {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::RangeClearContents {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::RangeClearAll {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::RemoveCells {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::RemoveDuplicateRows {
                sheet,
                row,
                column,
                width,
                height,
                ..
            }
            | Diff::ReorderRows {
                sheet,
                row,
                column,
                width,
                height,
                ..
            } => {
                cells
                    .areas
                    .push(cell_area(*sheet, *row, *column, *width, *height));
                cells
                    .content
                    .push(cell_area(*sheet, *row, *column, *width, *height));
            }
            Diff::RepeatFormulas {
                sheet,
                column,
                row,
                height,
                ..
            } => {
                let area = || cell_area(*sheet, *row, *column, 1, *height);
                cells.areas.push(area());
                cells.content.push(area());
            }
            Diff::FillStyle {
                sheet,
                row,
                column,
                width,
                height,
                ..
            } => cells
                .areas
                .push(cell_area(*sheet, *row, *column, *width, *height)),
            Diff::PaintFormat {
                sheet,
                row,
                column,
                width,
                height,
                cell_changes,
                ..
            } => {
                if !cell_changes.is_empty() {
                    cells
                        .areas
                        .push(cell_area(*sheet, *row, *column, *width, *height));
                }
            }
            Diff::InsertRows { sheet, .. }
            | Diff::DeleteRows { sheet, .. }
            | Diff::InsertColumns { sheet, .. }
            | Diff::DeleteColumns { sheet, .. }
            | Diff::MoveColumns { sheet, .. }
            | Diff::MoveRows { sheet, .. } => cells.sheets.push(*sheet),
            Diff::RestoreFormulas { formulas, .. } => cells.areas.extend(
                formulas
                    .iter()
                    .map(|kept| cell_area(kept.sheet, kept.row, kept.column, 1, 1)),
            ),
            Diff::RestoreLineLosses { losses, .. } => cells.areas.extend(
                losses
                    .formulas
                    .iter()
                    .map(|lost| cell_area(lost.sheet, lost.row, lost.column, 1, 1)),
            ),
            Diff::SetColumnWidth { .. }
            | Diff::SetColumnHidden { .. }
            | Diff::SetRowHeight { .. }
            | Diff::SetRowHidden { .. }
            | Diff::SetColumnStyles { .. }
            | Diff::SetRowStyle { .. }
            | Diff::DeleteRowStyle { .. }
            | Diff::SetFrozenRowsCount { .. }
            | Diff::SetFrozenColumnsCount { .. }
            | Diff::SetShowGridLines { .. }
            | Diff::SetDefaultSizes { .. }
            | Diff::SetRowEntries { .. }
            | Diff::SetColumnEntries { .. }
            | Diff::SetShowRowColHeaders { .. }
            | Diff::SetAutoFilter { .. }
            | Diff::FlipRowsHidden { .. }
            | Diff::AddConditionalFormatting { .. }
            | Diff::DeleteConditionalFormatting { .. }
            | Diff::UpdateConditionalFormatting { .. }
            | Diff::SwapConditionalFormattingPriority { .. }
            | Diff::SetSheetColor { .. }
            | Diff::SetSheetState { .. } => {}
            Diff::DeleteSheet { .. }
            | Diff::NewSheet { .. }
            | Diff::DuplicateSheet { .. }
            | Diff::RenameSheet { .. }
            | Diff::RenameTableColumns { .. }
            | Diff::MoveSheet { .. }
            | Diff::SetTheme { .. }
            | Diff::CreateDefinedName { .. }
            | Diff::DeleteDefinedName { .. }
            | Diff::UpdateDefinedName { .. }
            | Diff::SetLocale { .. }
            | Diff::SetWorkbookName { .. }
            | Diff::SetTimezone { .. }
            | Diff::CreateNamedStyle { .. }
            | Diff::DeleteNamedStyle { .. }
            | Diff::UpdateNamedStyle { .. } => return None,
        }
    }
    Some(cells)
}

/// A step of the history with the bytes it holds, counted when it is made.
#[derive(Encode, Decode)]
pub(crate) struct Step {
    pub(crate) diffs: DiffList,
    bytes: usize,
    // The bytes the caller keeps outside the history for the step.
    beside: usize,
}

// More than a caller keeps for a step, and little enough for the sum of any history read from
// a dump.
const MAX_BYTES_BESIDE: usize = u32::MAX as usize;

impl Step {
    pub(crate) fn new(mut diffs: DiffList) -> Step {
        diffs.shrink_to_fit();
        let bytes = size_of::<Step>() + diffs.heap_bytes();
        Step {
            diffs,
            bytes,
            beside: 0,
        }
    }

    fn total(&self) -> usize {
        self.bytes + self.beside
    }
}

pub(crate) struct History {
    pub(crate) undo_stack: VecDeque<Step>,
    pub(crate) redo_stack: Vec<Step>,
    // The bytes of the steps of both stacks.
    bytes: usize,
    limit: usize,
    // How many steps were dropped from the bottom of the undo stack.
    dropped: usize,
    // The last of them, which the newest step dropped. They are freed by the next edit, so
    // taking the newest step back can still give them back.
    evicted: VecDeque<Step>,
    // Whether the newest step was the last to change the history. Only an edit drops steps:
    // an undo or a redo that leaves the history past the limit waits for the next one.
    edited: bool,
}

impl Default for History {
    fn default() -> History {
        History {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            bytes: 0,
            limit: usize::MAX,
            dropped: 0,
            evicted: VecDeque::new(),
            edited: false,
        }
    }
}

impl History {
    /// A history read from a dump, which is not trusted with the size of its steps.
    pub(crate) fn restored(undo: VecDeque<Step>, redo: Vec<Step>, dropped: usize) -> History {
        let counted = |step: Step| Step {
            beside: step.beside.min(MAX_BYTES_BESIDE),
            ..Step::new(step.diffs)
        };
        let undo_stack: VecDeque<Step> = undo.into_iter().map(counted).collect();
        let redo_stack: Vec<Step> = redo.into_iter().map(counted).collect();
        let bytes = undo_stack.iter().chain(&redo_stack).map(Step::total).sum();
        History {
            undo_stack,
            redo_stack,
            bytes,
            dropped,
            ..History::default()
        }
    }

    pub fn push(&mut self, diff_list: DiffList) {
        self.clear_redo();
        self.free_evicted();
        let step = Step::new(diff_list);
        self.bytes += step.total();
        self.undo_stack.push_back(step);
        self.edited = true;
        self.drop_oldest();
    }

    /// Whether an edit, not an undo or a redo, was the last to change the history.
    pub(crate) fn ends_in_an_edit(&self) -> bool {
        self.edited
    }

    /// Adds to the newest step what followed from it.
    pub(crate) fn extend_newest(&mut self, diffs: DiffList) {
        if let Some(step) = self.undo_stack.back_mut() {
            let before = step.total();
            let beside = step.beside;
            let mut all = std::mem::take(&mut step.diffs);
            all.extend(diffs);
            *step = Step {
                beside,
                ..Step::new(all)
            };
            self.bytes = self.bytes - before + step.total();
        }
    }

    pub(crate) fn take_undo(&mut self) -> Option<Step> {
        self.edited = false;
        self.undo_stack.pop_back()
    }

    pub(crate) fn take_redo(&mut self) -> Option<Step> {
        self.edited = false;
        self.redo_stack.pop()
    }

    pub(crate) fn clear_redo(&mut self) {
        for step in std::mem::take(&mut self.redo_stack) {
            self.bytes -= step.total();
        }
    }

    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.drop_oldest();
        self.free_evicted();
    }

    pub(crate) fn limit_next_edits(&mut self, limit: usize) {
        self.limit = limit;
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn free_evicted(&mut self) {
        self.evicted = VecDeque::new();
    }

    /// Gives back the steps the newest one dropped, once it is taken back.
    pub(crate) fn restore_evicted(&mut self) {
        while let Some(step) = self.evicted.pop_back() {
            self.bytes += step.total();
            self.dropped -= 1;
            self.undo_stack.push_front(step);
        }
    }

    pub(crate) fn weigh_undo(&mut self, beside: usize) {
        if let Some(step) = self.undo_stack.back_mut() {
            let beside = beside.min(MAX_BYTES_BESIDE);
            self.bytes = self.bytes - step.beside + beside;
            step.beside = beside;
        }
        if self.edited {
            self.drop_oldest();
        }
    }

    pub(crate) fn weigh_redo(&mut self, beside: usize) {
        if let Some(step) = self.redo_stack.last_mut() {
            let beside = beside.min(MAX_BYTES_BESIDE);
            self.bytes = self.bytes - step.beside + beside;
            step.beside = beside;
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn dropped(&self) -> usize {
        self.dropped
    }

    pub(crate) fn forgotten(&self) -> usize {
        self.dropped - self.evicted.len()
    }

    /// The step the next undo takes is never dropped, however large, as it can be the one
    /// just made.
    fn drop_oldest(&mut self) {
        while self.bytes > self.limit && self.undo_stack.len() > 1 {
            let Some(step) = self.undo_stack.pop_front() else {
                return;
            };
            self.bytes -= step.total();
            self.dropped += 1;
            self.evicted.push_back(step);
        }
    }

    /// Keeps in the step just undone the formulas of the sheets that undoing it removed.
    pub(crate) fn keep_removed_formulas(&mut self, removed: RemovedFormulas) {
        let Some(step) = self.redo_stack.last_mut() else {
            return;
        };
        for (position, kept) in removed {
            if let Some(Diff::NewSheet { formulas, .. } | Diff::DuplicateSheet { formulas, .. }) =
                step.diffs.get_mut(position)
            {
                let (before, after) = (formulas.heap_bytes(), kept.heap_bytes());
                step.bytes = step.bytes - before + after;
                self.bytes = self.bytes - before + after;
                *formulas = kept;
            }
        }
    }
}

#[derive(Clone, Encode, Decode)]
pub enum DiffType {
    Undo,
    Redo,
}

#[derive(Clone, Encode, Decode)]
pub struct QueueDiffs {
    pub r#type: DiffType,
    pub list: DiffList,
}
