use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{parser::parse_range, types::Area},
    formatter::format::format_number,
    types::{Cell, Worksheet},
    user_model::history::{Diff, KeptCell},
    UserModel,
};

/// Why rows were not removed; every refusal leaves the model untouched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveDuplicatesError {
    /// No column was given to compare.
    NoKeyColumns,
    /// A column to compare, this one, lies outside the area.
    KeyColumnOutside(i32),
    /// The area overlaps a merged range; the first one, top to bottom then left to right.
    MergedCells {
        /// The first row of the merged range.
        row: i32,
        /// The first column of the merged range.
        column: i32,
        /// The number of columns of the merged range.
        width: i32,
        /// The number of rows of the merged range.
        height: i32,
    },
    /// A row that would move holds a cell of an array of more than one cell, which can only
    /// move whole.
    ArrayInRange {
        /// The row of the array's anchor.
        row: i32,
        /// The column of the array's anchor.
        column: i32,
        /// The number of columns of the array.
        width: i32,
        /// The number of rows of the array.
        height: i32,
    },
    /// The rows to compare times the key columns, or the empty cells that moving the rows
    /// would write to keep their style, are more than one step allows.
    TooManyCells,
    /// The model rejected the sheet, the area or the header rows.
    Model(String),
}

impl From<String> for RemoveDuplicatesError {
    fn from(message: String) -> Self {
        RemoveDuplicatesError::Model(message)
    }
}

impl std::fmt::Display for RemoveDuplicatesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoveDuplicatesError::NoKeyColumns => write!(f, "No column was given to compare"),
            RemoveDuplicatesError::KeyColumnOutside(column) => {
                write!(f, "Column {column} is outside the area")
            }
            RemoveDuplicatesError::MergedCells { .. } => {
                write!(f, "Duplicates cannot be removed from merged cells")
            }
            RemoveDuplicatesError::ArrayInRange { .. } => {
                write!(f, "Duplicates cannot be removed from part of an array")
            }
            RemoveDuplicatesError::TooManyCells => {
                write!(f, "Too many cells to remove duplicates from at once")
            }
            RemoveDuplicatesError::Model(message) => write!(f, "{message}"),
        }
    }
}

/// What [UserModel::remove_duplicate_rows] did, counted in rows below the header rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemovedRows {
    /// Rows that matched an earlier row and were removed.
    pub removed: u32,
    /// Rows left: the first of each set of matching rows.
    pub remaining: u32,
    /// Removed rows that sat on a hidden row, hidden by hand or by a filter.
    pub hidden_removed: u32,
}

// Each key cell takes four bytes, so the keys of one step stay under 80 MB: room for the
// million rows by six columns a selection reaches, never for the 17 billion cells of a sheet.
const MAX_KEY_CELLS: u64 = 20_000_000;
// An empty cell written to keep a moved slot's style takes about 40 bytes in the sheet, so
// these stay under 160 MB.
const MAX_RESTYLED_SLOTS: u64 = 4_000_000;

fn within_key_budget(rows: i32, key_columns: usize) -> bool {
    u64::try_from(rows).unwrap_or(0) * key_columns as u64 <= MAX_KEY_CELLS
}

fn valid_area(area: &Area) -> bool {
    area.width > 0
        && area.height > 0
        && area.row >= 1
        && area.column >= 1
        && i64::from(area.row) + i64::from(area.height) - 1 <= i64::from(LAST_ROW)
        && i64::from(area.column) + i64::from(area.width) - 1 <= i64::from(LAST_COLUMN)
}

// Whether each row of `keys`, `width` ids to a row, is the first with its ids. The set
// compares the ids themselves, so rows match only when every id does: a hash collision
// never removes a row.
fn first_occurrences(keys: &[u32], width: NonZeroUsize) -> Vec<bool> {
    let mut seen = HashSet::with_capacity(keys.len() / width.get());
    keys.chunks_exact(width.get())
        .map(|row| seen.insert(row))
        .collect()
}

// Each kept row of `block` and the row it moves to, top to bottom; `removed` is ascending.
fn moves(block: &Area, removed: &[i32]) -> impl Iterator<Item = (i32, i32)> + '_ {
    let mut removed = removed.iter().peekable();
    (block.row..block.row + block.height)
        .filter(move |row| removed.next_if_eq(&row).is_none())
        .zip(block.row..)
}

// The style a slot without a cell shows in the rows of a block: its row's when the row's
// first entry has a format of its own, else its column's. Row entries stay with the sheet
// row, so a slot moved to a row whose own style differs is written as an empty cell.
struct EmptyStyles {
    rows: HashMap<i32, i32>,
    // Read only when `rows` is not empty, which is the only case two rows can differ.
    columns: Vec<i32>,
    first_column: i32,
}

impl EmptyStyles {
    fn of(worksheet: &Worksheet, block: &Area) -> EmptyStyles {
        let rows_in_block = block.row..block.row + block.height;
        let mut first_entries = HashMap::new();
        for entry in worksheet
            .rows
            .iter()
            .filter(|entry| rows_in_block.contains(&entry.r))
        {
            first_entries
                .entry(entry.r)
                .or_insert(entry.custom_format.then_some(entry.s));
        }
        let rows: HashMap<i32, i32> = first_entries
            .into_iter()
            .filter_map(|(row, style)| Some((row, style?)))
            .collect();
        let columns = if rows.is_empty() {
            Vec::new()
        } else {
            (block.column..block.column + block.width)
                .map(|column| {
                    worksheet
                        .cols
                        .iter()
                        .find(|entry| entry.min <= column && column <= entry.max)
                        .map_or(0, |entry| entry.style.unwrap_or(0))
                })
                .collect()
        };
        EmptyStyles {
            rows,
            columns,
            first_column: block.column,
        }
    }

    fn row(&self, row: i32) -> Option<i32> {
        self.rows.get(&row).copied()
    }

    fn shown(&self, row: i32, column: i32) -> i32 {
        self.row(row)
            .unwrap_or_else(|| self.columns[(column - self.first_column) as usize])
    }
}

// Every cell a step of [Diff::RemoveDuplicateRows] writes or clears: where each recorded
// cell was and, for a kept row, where it lands. Cells that were not there before nor after
// do not change.
pub(super) fn changed_cells<'a>(
    sheet: u32,
    removed_rows: &'a [i32],
    old_cells: &'a [KeptCell],
) -> impl Iterator<Item = (u32, i32, i32)> + 'a {
    old_cells.iter().flat_map(move |kept| {
        let above = removed_rows.partition_point(|row| *row < kept.row);
        let kept_row = removed_rows.get(above) != Some(&kept.row);
        let landed = (kept_row && above > 0).then(|| (sheet, kept.row - above as i32, kept.column));
        std::iter::once((sheet, kept.row, kept.column)).chain(landed)
    })
}

impl UserModel<'_> {
    /// Removes the rows of `area` below its first `header_rows` rows whose cells in
    /// `key_columns` match those of an earlier such row, as one undo step, the way Excel's
    /// Remove Duplicates does. Cells match when they show the same text ignoring case, so
    /// the number 1 and the text "1" match and so do two blank cells. The first of each set
    /// of matching rows is kept; the rows below move up within `area` only, their formulas
    /// rewritten for their new row, and the rows freed at the bottom of `area` are emptied,
    /// formats included. Cells outside `area` never move, and references to cells of `area`
    /// keep their addresses. Nothing is written, nor an undo step added, when no row
    /// matches.
    ///
    /// Refuses, changing nothing, an area that overlaps merged cells and one whose rows that
    /// would move hold part of an array of more than one cell.
    pub fn remove_duplicate_rows(
        &mut self,
        area: &Area,
        header_rows: i32,
        key_columns: &[i32],
    ) -> Result<RemovedRows, RemoveDuplicatesError> {
        if !valid_area(area) {
            return Err(RemoveDuplicatesError::Model("Invalid area".to_string()));
        }
        if !(0..=area.height).contains(&header_rows) {
            return Err(RemoveDuplicatesError::Model(
                "Invalid number of header rows".to_string(),
            ));
        }
        let key_width =
            NonZeroUsize::new(key_columns.len()).ok_or(RemoveDuplicatesError::NoKeyColumns)?;
        let columns = area.column..area.column + area.width;
        if let Some(column) = key_columns.iter().find(|column| !columns.contains(column)) {
            return Err(RemoveDuplicatesError::KeyColumnOutside(*column));
        }
        if let Some((row, column, width, height)) = self.first_merge_in(area)? {
            return Err(RemoveDuplicatesError::MergedCells {
                row,
                column,
                width,
                height,
            });
        }
        let first_row = area.row + header_rows;
        let last_row = area.row + area.height - 1;
        if !within_key_budget(last_row - first_row + 1, key_columns.len()) {
            return Err(RemoveDuplicatesError::TooManyCells);
        }
        let keep = first_occurrences(
            &self.key_ids(area.sheet, first_row, last_row, key_columns)?,
            key_width,
        );
        let removed_rows: Vec<i32> = (first_row..)
            .zip(&keep)
            .filter(|(_, kept)| !**kept)
            .map(|(row, _)| row)
            .collect();
        let remaining = (keep.len() - removed_rows.len()) as u32;
        let Some(&first_removed) = removed_rows.first() else {
            return Ok(RemovedRows {
                removed: 0,
                remaining,
                hidden_removed: 0,
            });
        };
        let block = Area {
            sheet: area.sheet,
            row: first_removed,
            column: area.column,
            width: area.width,
            height: last_row - first_removed + 1,
        };
        if let Some((row, column, width, height)) = self.array_in(&block)? {
            return Err(RemoveDuplicatesError::ArrayInRange {
                row,
                column,
                width,
                height,
            });
        }
        if self.restyled_slots(&block, &removed_rows)? > MAX_RESTYLED_SLOTS {
            return Err(RemoveDuplicatesError::TooManyCells);
        }
        let hidden_removed = self.hidden_among(area.sheet, &removed_rows)?;
        let (old_cells, empty_rows) = self.block_cells(&block)?;
        // All or nothing: a write that fails puts back what was there, before any undo step.
        if let Err(error) = self.compact_rows(&block, &removed_rows) {
            self.restore_rows(&block, &old_cells, &empty_rows)?;
            return Err(error.into());
        }
        let removed = removed_rows.len() as u32;
        self.push_diff_list(vec![Diff::RemoveDuplicateRows {
            sheet: block.sheet,
            row: block.row,
            column: block.column,
            width: block.width,
            height: block.height,
            removed_rows,
            old_cells,
            empty_rows,
        }]);
        self.evaluate_if_not_paused();
        Ok(RemovedRows {
            removed,
            remaining,
            hidden_removed,
        })
    }

    // The first merged range overlapping `area`, as (row, column, width, height). A merge
    // that does not read as a range covers no cell the model can tell.
    fn first_merge_in(&self, area: &Area) -> Result<Option<(i32, i32, i32, i32)>, String> {
        let worksheet = self.model.workbook.worksheet(area.sheet)?;
        let last_row = area.row + area.height - 1;
        let last_column = area.column + area.width - 1;
        Ok(worksheet
            .merge_cells
            .iter()
            .filter_map(|merge| parse_range(merge).ok())
            .map(|(left, top, right, bottom)| {
                let (row, column) = (top.min(bottom), left.min(right));
                (
                    row,
                    column,
                    (right - left).abs() + 1,
                    (bottom - top).abs() + 1,
                )
            })
            .filter(|(row, column, width, height)| {
                *row <= last_row
                    && row + height - 1 >= area.row
                    && *column <= last_column
                    && column + width - 1 >= area.column
            })
            .min_by_key(|(row, column, ..)| (*row, *column)))
    }

    // Each key cell as an id, per column, of its lowercased shown text, row by row: a row's
    // key is a few integers and each distinct text is kept once. The text is the one
    // `Model::get_formatted_cell_value` gives, with each style's number format read once.
    fn key_ids(
        &self,
        sheet: u32,
        first_row: i32,
        last_row: i32,
        key_columns: &[i32],
    ) -> Result<Vec<u32>, String> {
        let model = &self.model;
        let worksheet = model.workbook.worksheet(sheet)?;
        let rows = (last_row - first_row + 1).max(0) as usize;
        let mut ids = Vec::with_capacity(rows * key_columns.len());
        let mut texts: Vec<HashMap<String, u32>> = vec![HashMap::new(); key_columns.len()];
        let mut formats: HashMap<i32, String> = HashMap::new();
        for row in first_row..=last_row {
            if !worksheet.sheet_data.has_row(row) {
                for known in texts.iter_mut() {
                    let next = known.len() as u32;
                    ids.push(*known.entry(String::new()).or_insert(next));
                }
                continue;
            }
            for (column, known) in key_columns.iter().zip(texts.iter_mut()) {
                let shown = match worksheet.cell(row, *column) {
                    None => String::new(),
                    Some(cell) => {
                        let style = cell.get_style();
                        let format: &str = match formats.entry(style) {
                            Entry::Occupied(entry) => entry.into_mut(),
                            Entry::Vacant(entry) => {
                                entry.insert(model.workbook.styles.get_style(style)?.num_fmt)
                            }
                        };
                        cell.formatted_value(
                            &model.workbook.shared_strings,
                            model.language,
                            |value| format_number(value, format, model.locale).text,
                        )
                    }
                };
                // Excel compares the value a cell shows, not the one it holds, ignoring case.
                let text = shown.to_lowercase();
                let next = known.len() as u32;
                ids.push(*known.entry(text).or_insert(next));
            }
        }
        Ok(ids)
    }

    // The anchor and size of the first array of more than one cell with a cell in `block`,
    // as (row, column, width, height). Moving part of one would split it.
    fn array_in(&self, block: &Area) -> Result<Option<(i32, i32, i32, i32)>, String> {
        let data = &self.model.workbook.worksheet(block.sheet)?.sheet_data;
        let columns = block.column..block.column + block.width;
        for row in block.row..block.row + block.height {
            for (column, cell) in data.row_cells(row) {
                if !columns.contains(&column) {
                    continue;
                }
                let array = match cell {
                    Cell::ArrayFormula(array) if array.r != (1, 1) => Some((row, column, array.r)),
                    Cell::SpillCell(spill) => {
                        let (anchor_row, anchor_column) = spill.a;
                        let size = match data.get(anchor_row, anchor_column) {
                            Some(Cell::ArrayFormula(array)) => array.r,
                            _ => (1, 1),
                        };
                        Some((anchor_row, anchor_column, size))
                    }
                    _ => None,
                };
                if let Some((row, column, (width, height))) = array {
                    return Ok(Some((row, column, width, height)));
                }
            }
        }
        Ok(None)
    }

    fn hidden_among(&self, sheet: u32, rows: &[i32]) -> Result<u32, String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return Ok(0);
        };
        let mut hidden = HashMap::new();
        // IronCalc reads the first entry that names a row.
        for entry in worksheet
            .rows
            .iter()
            .filter(|entry| (*first..=*last).contains(&entry.r))
        {
            hidden.entry(entry.r).or_insert(entry.hidden);
        }
        Ok(rows
            .iter()
            .filter(|row| hidden.get(*row) == Some(&true))
            .count() as u32)
    }

    // At most how many empty cells compacting `block` writes to keep the style of the slots
    // it moves, counted without visiting a slot.
    fn restyled_slots(&self, block: &Area, removed: &[i32]) -> Result<u64, String> {
        let worksheet = self.model.workbook.worksheet(block.sheet)?;
        let styles = EmptyStyles::of(worksheet, block);
        let columns = block.column..block.column + block.width;
        Ok(moves(block, removed)
            .filter(|(source, target)| styles.row(*source) != styles.row(*target))
            .map(|(source, _)| {
                let present = worksheet
                    .sheet_data
                    .row_columns(source)
                    .filter(|column| columns.contains(column))
                    .count();
                (block.width as u64).saturating_sub(present as u64)
            })
            .sum())
    }

    // The cells of `block` as they are, and the rows of it that are there without a cell,
    // which count towards the sheet's extent.
    fn block_cells(&self, block: &Area) -> Result<(Vec<KeptCell>, Vec<i32>), String> {
        let data = &self.model.workbook.worksheet(block.sheet)?.sheet_data;
        let columns = block.column..block.column + block.width;
        let mut cells = Vec::new();
        let mut empty_rows = Vec::new();
        for row in block.row..block.row + block.height {
            if data.has_row(row) && data.row_len(row) == 0 {
                empty_rows.push(row);
            }
            cells.extend(
                data.row_cells(row)
                    .filter(|(column, _)| columns.contains(column))
                    .map(|(column, cell)| KeptCell {
                        row,
                        column,
                        cell: cell.clone(),
                    }),
            );
        }
        Ok((cells, empty_rows))
    }

    // Moves each row of `block` not in `removed`, which is ascending, up past the removed
    // rows above it, formulas rewritten for their new row, and empties the rows freed at the
    // bottom. `block` starts at its first removed row, so every row moved goes up and is read
    // before anything is written over it.
    pub(super) fn compact_rows(&mut self, block: &Area, removed: &[i32]) -> Result<(), String> {
        self.fold_spills(block)?;
        let styles = EmptyStyles::of(self.model.workbook.worksheet(block.sheet)?, block);
        let mut known_formulas = None;
        let mut freed = block.row;
        for (source, target) in moves(block, removed) {
            self.move_row(block, (source, target), &styles, &mut known_formulas)?;
            freed = target + 1;
        }
        for row in freed..block.row + block.height {
            self.clear_row(block, row)?;
        }
        Ok(())
    }

    // Puts back the cells of `block` that `old_cells` and `empty_rows` recorded.
    pub(super) fn restore_rows(
        &mut self,
        block: &Area,
        old_cells: &[KeptCell],
        empty_rows: &[i32],
    ) -> Result<(), String> {
        self.fold_spills(block)?;
        for row in block.row..block.row + block.height {
            self.clear_row(block, row)?;
        }
        let worksheet = self.model.workbook.worksheet_mut(block.sheet)?;
        for kept in old_cells {
            worksheet.update_cell(kept.row, kept.column, kept.cell.clone())?;
        }
        for row in empty_rows {
            if !worksheet.sheet_data.has_row(*row) {
                worksheet
                    .sheet_data
                    .insert_row(*row, std::iter::empty::<(i32, Cell)>());
            }
        }
        Ok(())
    }

    // The spills of the dynamic arrays anchored in `block` are not recorded: evaluation makes
    // them. Before the cells of `block` are written, each such array is folded back to its
    // anchor cell, so none of its spilled cells is moved or left behind.
    fn fold_spills(&mut self, block: &Area) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(block.sheet)?;
        let columns = block.column..block.column + block.width;
        let mut anchors = Vec::new();
        for row in block.row..block.row + block.height {
            let cells = worksheet.sheet_data.row_cells(row);
            for (column, cell) in cells.filter(|(column, _)| columns.contains(column)) {
                if let Some(size) = cell.dynamic_range().filter(|size| *size != (1, 1)) {
                    anchors.push((row, column, size));
                }
            }
        }
        for (row, column, (width, height)) in anchors {
            for spill_row in row..row + height {
                for spill_column in column..column + width {
                    if worksheet
                        .cell(spill_row, spill_column)
                        .and_then(Cell::spill_anchor)
                        == Some((row, column))
                    {
                        worksheet.cell_clear_spill(spill_row, spill_column)?;
                    }
                }
            }
            if let Some(Cell::ArrayFormula(array)) = worksheet.cell_mut(row, column) {
                array.r = (1, 1);
            }
        }
        Ok(())
    }

    // Writes the cells of row `source` of `block` over row `target` of it, formulas rewritten
    // for their new row, and gives each slot without a cell the style it showed.
    fn move_row(
        &mut self,
        block: &Area,
        (source, target): (i32, i32),
        styles: &EmptyStyles,
        known_formulas: &mut Option<HashMap<String, i32>>,
    ) -> Result<(), String> {
        let sheet = block.sheet;
        let columns = block.column..block.column + block.width;
        let moved = self
            .model
            .workbook
            .worksheet(sheet)?
            .sheet_data
            .row_cells(source)
            .filter(|(column, _)| columns.contains(column))
            .map(|(column, cell)| {
                let formula = if cell.has_formula() {
                    Some(
                        self.model
                            .extend_to(sheet, source, column, target, column)?,
                    )
                } else {
                    None
                };
                Ok((column, formula, cell.clone()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let restyled: Vec<(i32, i32)> = if styles.row(source) == styles.row(target) {
            Vec::new()
        } else {
            columns
                .clone()
                .filter(|column| {
                    moved
                        .binary_search_by_key(column, |(moved, ..)| *moved)
                        .is_err()
                })
                .map(|column| (column, styles.shown(source, column)))
                .filter(|(column, style)| *style != styles.shown(target, *column))
                .collect()
        };
        self.clear_row(block, target)?;
        for (column, formula, mut cell) in moved {
            if let Some(formula) = formula {
                let text = formula.strip_prefix('=').unwrap_or(&formula);
                let hint = cell.get_formula().unwrap_or(-1);
                let (index, _) = self.model.store_formula_known(
                    sheet,
                    target,
                    column,
                    text,
                    hint,
                    known_formulas,
                )?;
                cell.set_formula(index);
            }
            self.model
                .workbook
                .worksheet_mut(sheet)?
                .update_cell(target, column, cell)?;
        }
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        for (column, style) in restyled {
            worksheet.update_cell(target, column, Cell::EmptyCell { s: style })?;
        }
        Ok(())
    }

    fn clear_row(&mut self, block: &Area, row: i32) -> Result<(), String> {
        let data = &mut self.model.workbook.worksheet_mut(block.sheet)?.sheet_data;
        let columns = block.column..block.column + block.width;
        let cleared: Vec<i32> = data
            .row_columns(row)
            .filter(|column| columns.contains(column))
            .collect();
        for column in cleared {
            data.remove(row, column);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(n: usize) -> NonZeroUsize {
        NonZeroUsize::new(n).unwrap()
    }

    #[test]
    fn the_key_budget_holds_exactly_twenty_million_key_cells() {
        assert!(within_key_budget(1_000_000, 20));
        assert!(!within_key_budget(1_000_001, 20));
        assert!(within_key_budget(1_000_000, 6));
        assert!(!within_key_budget(1_048_576, 16_384));
    }

    #[test]
    fn the_first_of_each_set_of_equal_rows_is_kept_in_order() {
        let keys = [1, 2, 1, 3, 2, 1];
        assert_eq!(
            first_occurrences(&keys, width(1)),
            [true, true, false, true, false, false]
        );
    }

    #[test]
    fn rows_match_only_when_every_key_matches() {
        let keys = [1, 1, 1, 2, 1, 1, 2, 1];
        assert_eq!(
            first_occurrences(&keys, width(2)),
            [true, true, false, true]
        );
    }

    #[test]
    fn no_rows_keep_nothing_and_equal_rows_keep_one() {
        assert!(first_occurrences(&[], width(3)).is_empty());
        assert_eq!(
            first_occurrences(&[7, 7, 7, 7], width(1)),
            [true, false, false, false]
        );
        assert_eq!(first_occurrences(&[1, 2, 3], width(1)), [true, true, true]);
    }

    fn kept(row: i32, column: i32) -> KeptCell {
        KeptCell {
            row,
            column,
            cell: Cell::default(),
        }
    }

    #[test]
    fn a_kept_row_changes_where_it_was_and_where_it_lands() {
        let removed = [3, 5];
        let old = [kept(3, 1), kept(4, 1), kept(6, 2)];
        let changed: Vec<_> = changed_cells(0, &removed, &old).collect();
        assert_eq!(
            changed,
            [(0, 3, 1), (0, 4, 1), (0, 3, 1), (0, 6, 2), (0, 4, 2)]
        );
    }
}
