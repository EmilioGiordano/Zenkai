// A sheet's AutoFilter lives in the model (`ironcalc::base::types::AutoFilter`), with the
// rows it hides listed apart from rows hidden by hand, which no filter command shows.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;

use ironcalc::base::cell::CellValue;
use ironcalc::base::types::{
    AutoFilter, CellType, FilterColumn, FilterCriteria, SortCondition, SortState, Worksheet,
};
use ironcalc::base::{Model, UserModel};
use zenkai_types::{
    CellPos, ColIdx, ColumnCriteria, FilterItem, FilterList, FilterView, MAX_FILTER_ITEMS, Range,
    RowIdx, SheetId, ShownValues,
};

use crate::error::EngineError;
use crate::shown_cells::UNREADABLE_CELL;
use crate::workbook::{Engine, Workbook, col_i32, row_i32};

fn rejected(message: &str) -> EngineError {
    EngineError::Rejected(message.to_string())
}

fn model_error(message: String) -> EngineError {
    EngineError::Rejected(message)
}

fn row_index(row: i32) -> RowIdx {
    RowIdx::clamped(i64::from(row) - 1)
}

fn col_index(column: i32) -> ColIdx {
    ColIdx::clamped(i64::from(column) - 1)
}

fn worksheet<'a>(model: &'a Model, sheet: SheetId) -> Result<&'a Worksheet, EngineError> {
    model
        .workbook
        .worksheet(sheet.0)
        .map_err(|_| EngineError::UnknownSheet(sheet))
}

// The hidden rows of `rows`, sorted. IronCalc keeps a row's entries unsorted, so they are
// all looked at, but only those hidden in `rows` are kept.
fn hidden_rows_in(worksheet: &Worksheet, rows: RangeInclusive<i32>) -> Vec<i32> {
    let mut hidden: Vec<i32> = worksheet
        .rows
        .iter()
        .filter(|row| row.hidden && rows.contains(&row.r))
        .map(|row| row.r)
        .collect();
    hidden.sort_unstable();
    hidden.dedup();
    hidden
}

// The hidden rows, read as IronCalc reads them: the first entry of a row counts.
fn hidden_rows(model: &Model, sheet: SheetId) -> Result<HashSet<i32>, EngineError> {
    let worksheet = worksheet(model, sheet)?;
    let mut seen = HashSet::with_capacity(worksheet.rows.len());
    let mut hidden = HashSet::new();
    for row in &worksheet.rows {
        if seen.insert(row.r) && row.hidden {
            hidden.insert(row.r);
        }
    }
    Ok(hidden)
}

// The bytes of the texts a filter list holds at most, each held three times while the list
// is built: as shown, ignoring case, and in the index by text. Excel's 10,000 items with
// labels of 255 bytes, longer than any column shows, take 2.5 MB.
const MAX_FILTER_LIST_TEXT_BYTES: usize = 4 * 1024 * 1024;

// Excel's order for a filter list, the order of an ascending sort.
#[derive(Clone, Debug)]
struct ItemOrder {
    rank: u8,
    number: f64,
    text: String,
}

impl PartialEq for ItemOrder {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for ItemOrder {}

impl PartialOrd for ItemOrder {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ItemOrder {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank
            .cmp(&other.rank)
            .then(self.number.total_cmp(&other.number))
            .then_with(|| self.text.cmp(&other.text))
    }
}

// What a filter reads of a cell: the text it shows, which Excel's criteria match ignoring
// case, and where it goes in the list.
struct Shown {
    text: String,
    order: ItemOrder,
}

// Read as the grid reads a cell, so the list shows what the cells show.
fn shown(model: &Model, sheet: SheetId, row: i32, column: i32) -> Shown {
    let readable = match model.get_formatted_cell_value(sheet.0, row, column) {
        Ok(text) => Some(text),
        Err(error) => {
            tracing::warn!(%error, row, column, "could not read cell");
            None
        }
    };
    let is_error = readable.is_none()
        || model
            .workbook
            .worksheet(sheet.0)
            .ok()
            .and_then(|worksheet| worksheet.cell(row, column))
            .is_some_and(|cell| matches!(cell.get_type(), CellType::ErrorValue));
    let text = readable.unwrap_or_else(|| UNREADABLE_CELL.to_string());
    let (rank, number) = match model.get_cell_value_by_index(sheet.0, row, column) {
        _ if is_error => (3, 0.0),
        Ok(CellValue::Number(number)) => (0, number),
        Ok(CellValue::Boolean(value)) => (2, f64::from(u8::from(value))),
        _ => (1, 0.0),
    };
    let lower = text.to_lowercase();
    Shown {
        order: ItemOrder {
            rank,
            number,
            text: lower,
        },
        text,
    }
}

// Which of a filter's criteria a test of its rows reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CriteriaRead {
    All,
    // Every column but this offset, as the column's own list shows.
    AllBut(i32),
    // Only the lists of values, which the engine evaluates.
    Values,
}

// The criteria of a filter's columns, ready to test rows against. The rules kept from the
// file hide the filter's kept rows, whichever of them hid each one.
struct RowCriteria<'a> {
    values: Vec<(i32, HashSet<String>, bool)>,
    kept_rows: &'a [i32],
}

impl<'a> RowCriteria<'a> {
    fn of(filter: &'a AutoFilter, read: CriteriaRead) -> RowCriteria<'a> {
        let mut criteria = RowCriteria {
            values: Vec::new(),
            kept_rows: &[],
        };
        for column in &filter.columns {
            if read == CriteriaRead::AllBut(column.column) {
                continue;
            }
            match &column.criteria {
                FilterCriteria::None => {}
                FilterCriteria::Values { values, blank } => criteria.values.push((
                    filter.first_column + column.column,
                    values.iter().map(|v| v.to_lowercase()).collect(),
                    *blank,
                )),
                FilterCriteria::Kept(_) if read != CriteriaRead::Values => {
                    criteria.kept_rows = &filter.kept_rows;
                }
                FilterCriteria::Kept(_) => {}
            }
        }
        criteria
    }

    fn passes(&self, model: &Model, sheet: SheetId, row: i32) -> bool {
        self.kept_rows.binary_search(&row).is_err()
            && self.values.iter().all(|(column, values, blank)| {
                let text = shown(model, sheet, row, *column).order.text;
                if text.is_empty() {
                    *blank
                } else {
                    values.contains(&text)
                }
            })
    }
}

// A file does not say which criterion hid a row, so the kept rules of each filter are
// taken to hide the rows it hides that every list of values lets through, read from the
// values the file stores, the ones Excel filtered by.
pub(crate) fn narrow_kept_rows(model: &mut Model) {
    for (sheet, index) in (0u32..).zip(0..model.workbook.worksheets.len()) {
        let Some(filter) = &model.workbook.worksheets[index].auto_filter else {
            continue;
        };
        if !filter.has_kept_rules() {
            continue;
        }
        let sheet = SheetId(sheet);
        let values = RowCriteria::of(filter, CriteriaRead::Values);
        let kept: Vec<i32> = filter
            .kept_rows
            .iter()
            .copied()
            .filter(|row| values.passes(model, sheet, *row))
            .collect();
        if let Some(filter) = &mut model.workbook.worksheets[index].auto_filter {
            filter.kept_rows = kept;
        }
    }
}

fn criteria_view(criteria: &FilterCriteria) -> Option<ColumnCriteria> {
    match criteria {
        FilterCriteria::None => None,
        FilterCriteria::Values { values, blank } => Some(ColumnCriteria::Values(ShownValues {
            values: values.clone(),
            blanks: *blank,
        })),
        FilterCriteria::Kept(_) => Some(ColumnCriteria::Custom),
    }
}

fn put_filter(
    model: &mut UserModel<'static>,
    sheet: SheetId,
    filter: Option<AutoFilter>,
    rows: &[(i32, bool)],
) -> Result<(), String> {
    model
        .set_auto_filter(sheet.0, filter)
        .and_then(|()| model.set_scattered_rows_hidden(sheet.0, rows))
}

// Sorted rows as runs of consecutive rows.
fn runs(rows: impl IntoIterator<Item = i32>) -> Vec<(i32, i32)> {
    let mut runs: Vec<(i32, i32)> = Vec::new();
    for row in rows {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == row => *last = row,
            _ => runs.push((row, row)),
        }
    }
    runs
}

impl Workbook {
    fn sheet_filter(&self, sheet: SheetId) -> Result<Option<&AutoFilter>, EngineError> {
        self.model
            .get_auto_filter(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))
    }

    fn existing_filter(&self, sheet: SheetId) -> Result<&AutoFilter, EngineError> {
        self.sheet_filter(sheet)?
            .ok_or_else(|| rejected("the sheet has no filter"))
    }

    // Writes `filter` and the hidden flags of `rows` as one undo step.
    fn write_filter(
        &mut self,
        sheet: SheetId,
        filter: Option<AutoFilter>,
        rows: &[(i32, bool)],
    ) -> Result<(), EngineError> {
        let written = self.model.edit_keeping_cells(|model| {
            model.begin_edit_group()?;
            let written = put_filter(model, sheet, filter, rows);
            let ended = model.end_edit_group();
            written.and(ended)
        });
        written
            .map_err(model_error)
            .inspect(|()| self.model.count_style_edit())
    }

    // Hides the data rows `filter`'s criteria reject and shows the others the filter hid,
    // leaving rows hidden by hand hidden, and lists the rows it hides in the filter.
    fn refilter(&mut self, sheet: SheetId, filter: AutoFilter) -> Result<(), EngineError> {
        let (filter, changes) = self.refiltered(sheet, filter)?;
        self.write_filter(sheet, Some(filter), &changes)
    }

    // Whether deleting `count` columns from `at` deletes a column of the filter holding
    // criteria.
    pub(crate) fn deletes_criteria(
        &self,
        sheet: SheetId,
        at: ColIdx,
        count: u16,
    ) -> Result<bool, EngineError> {
        let Some(filter) = self.sheet_filter(sheet)? else {
            return Ok(false);
        };
        let first = col_i32(at);
        let deleted = first..first + i32::from(count);
        Ok(filter.columns.iter().any(|column| {
            column.criteria != FilterCriteria::None
                && deleted.contains(&(filter.first_column + column.column))
        }))
    }

    // Applies the criteria the filter has left, as Excel does once a column holding some
    // is deleted. Runs inside the undo step of the deletion, which the caller opened.
    pub(crate) fn reapply_filter(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        let Some(filter) = self.sheet_filter(sheet)?.cloned() else {
            return Ok(());
        };
        if !filter.has_criteria() {
            return Ok(());
        }
        let (filter, changes) = self.refiltered(sheet, filter)?;
        self.model
            .edit_keeping_cells(|model| put_filter(model, sheet, Some(filter), &changes))
            .map_err(model_error)
            .inspect(|()| self.model.count_style_edit())
    }

    fn refiltered(
        &self,
        sheet: SheetId,
        mut filter: AutoFilter,
    ) -> Result<(AutoFilter, Vec<(i32, bool)>), EngineError> {
        if !filter.has_kept_rules() {
            filter.kept_rows.clear();
        }
        let model = self.model.get_model();
        let hidden = hidden_rows(model, sheet)?;
        let tests = RowCriteria::of(&filter, CriteriaRead::All);
        let mut changes = Vec::new();
        let mut filtered_rows = Vec::new();
        for row in filter.data_rows() {
            let hidden_now = hidden.contains(&row);
            let by_filter = hidden_now && filter.is_filtered(row);
            let by_hand = hidden_now && !by_filter;
            let fails = !tests.passes(model, sheet, row);
            if fails && !by_hand {
                filtered_rows.push(row);
            }
            if (by_hand || fails) != hidden_now {
                changes.push((row, by_hand || fails));
            }
        }
        filter.filtered_rows = filtered_rows;
        Ok((filter, changes))
    }

    // The rows of `range` an edit over it skips: in a filter that hides rows, as in Excel,
    // every hidden row of its data, the ones hidden by hand too. 0-based.
    pub(crate) fn skipped_rows(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<HashSet<u32>, EngineError> {
        let Some(filter) = self.sheet_filter(sheet)? else {
            return Ok(HashSet::new());
        };
        let first = (*filter.data_rows().start()).max(row_i32(range.start.row));
        let last = (*filter.data_rows().end()).min(row_i32(range.end.row));
        if filter.filtered_rows.is_empty() || first > last {
            return Ok(HashSet::new());
        }
        let worksheet = worksheet(self.model.get_model(), sheet)?;
        Ok(hidden_rows_in(worksheet, first..=last)
            .into_iter()
            .filter_map(|row| u32::try_from(row - 1).ok())
            .collect())
    }

    // Excel refuses to paste several rows over rows a filter hides: they would land in the
    // hidden rows too.
    pub(crate) fn check_paste_rows(
        &self,
        sheet: SheetId,
        target: Range,
    ) -> Result<(), EngineError> {
        if target.rows() > 1 && !self.skipped_rows(sheet, target)?.is_empty() {
            return Err(EngineError::FilteredPaste);
        }
        Ok(())
    }

    // The rows the filter lists are hidden: the model shows none without leaving the list.
    pub(crate) fn auto_filter(&self, sheet: SheetId) -> Option<FilterView> {
        let filter = self.sheet_filter(sheet).ok()??;
        let data_rows = filter.data_rows();
        let total = u32::try_from(data_rows.clone().count()).unwrap_or(0);
        let hidden_data =
            hidden_rows_in(worksheet(self.model.get_model(), sheet).ok()?, data_rows).len();
        let filtered_out = runs(filter.filtered_rows.iter().copied());
        let column = |offset: i32| col_index(filter.first_column + offset);
        Some(FilterView {
            range: Range::new(
                CellPos::new(row_index(filter.first_row), col_index(filter.first_column)),
                CellPos::new(row_index(filter.last_row), col_index(filter.last_column)),
            ),
            criteria: filter
                .columns
                .iter()
                .filter_map(|c| Some((column(c.column), criteria_view(&c.criteria)?)))
                .collect(),
            without_button: filter
                .columns
                .iter()
                .filter(|c| c.hidden_button || !c.show_button)
                .map(|c| column(c.column))
                .collect(),
            filtered_out: filtered_out
                .into_iter()
                .map(|(first, last)| (row_index(first), row_index(last)))
                .collect(),
            found: total.saturating_sub(u32::try_from(hidden_data).unwrap_or(u32::MAX)),
            total,
        })
    }

    // Turning the filter off shows every row it hid; turning it on hides nothing.
    pub(crate) fn toggle_auto_filter(
        &mut self,
        sheet: SheetId,
        range: Range,
    ) -> Result<(), EngineError> {
        if let Some(filter) = self.sheet_filter(sheet)? {
            let shown: Vec<(i32, bool)> = filter
                .filtered_rows
                .iter()
                .map(|row| (*row, false))
                .collect();
            return self.write_filter(sheet, None, &shown);
        }
        let filter = AutoFilter {
            first_row: row_i32(range.start.row),
            first_column: col_i32(range.start.col),
            last_row: row_i32(range.end.row),
            last_column: col_i32(range.end.col),
            columns: Vec::new(),
            filtered_rows: Vec::new(),
            kept_rows: Vec::new(),
            sort_state: None,
            extensions: String::new(),
        };
        self.write_filter(sheet, Some(filter), &[])
    }

    fn column_offset(filter: &AutoFilter, col: ColIdx) -> Result<i32, EngineError> {
        let column = col_i32(col);
        if !(filter.first_column..=filter.last_column).contains(&column) {
            return Err(rejected("the column is outside the filter"));
        }
        Ok(column - filter.first_column)
    }

    pub(crate) fn set_column_filter(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        shown: Option<ShownValues>,
    ) -> Result<(), EngineError> {
        let mut filter = self.existing_filter(sheet)?.clone();
        let offset = Workbook::column_offset(&filter, col)?;
        let criteria = match shown {
            Some(shown) => FilterCriteria::Values {
                values: shown.values,
                blank: shown.blanks,
            },
            None => FilterCriteria::None,
        };
        match filter.columns.iter_mut().find(|c| c.column == offset) {
            Some(column) => column.criteria = criteria,
            None => {
                filter.columns.push(FilterColumn {
                    column: offset,
                    criteria,
                    hidden_button: false,
                    show_button: true,
                });
                filter.columns.sort_by_key(|c| c.column);
            }
        }
        filter
            .columns
            .retain(|c| c.criteria != FilterCriteria::None || c.hidden_button || !c.show_button);
        self.refilter(sheet, filter)
    }

    // Excel's Clear: every criterion goes, the buttons stay.
    pub(crate) fn clear_filters(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        let mut filter = self.existing_filter(sheet)?.clone();
        for column in &mut filter.columns {
            column.criteria = FilterCriteria::None;
        }
        filter.columns.retain(|c| c.hidden_button || !c.show_button);
        self.refilter(sheet, filter)
    }

    // The column's distinct shown texts, merged ignoring case, from the data rows the other
    // columns' criteria let through, those containing `search` (ignoring case) only. Only
    // the first MAX_FILTER_ITEMS in Excel's order are kept, so the memory stays bounded
    // however many values the column holds.
    pub(crate) fn filter_values(
        &self,
        sheet: SheetId,
        col: ColIdx,
        search: &str,
    ) -> Result<FilterList, EngineError> {
        let filter = self.existing_filter(sheet)?;
        let offset = Workbook::column_offset(filter, col)?;
        let criteria = filter
            .columns
            .iter()
            .find(|c| c.column == offset)
            .map_or(FilterCriteria::None, |c| c.criteria.clone());
        if matches!(criteria, FilterCriteria::Kept(_)) {
            return Ok(FilterList {
                custom: true,
                ..FilterList::default()
            });
        }
        let model = self.model.get_model();
        let others = RowCriteria::of(filter, CriteriaRead::AllBut(offset));
        let search = search.to_lowercase();
        let column = filter.first_column + offset;
        let mut items: BTreeMap<ItemOrder, (String, u32)> = BTreeMap::new();
        let mut by_text: HashMap<String, ItemOrder> = HashMap::new();
        let mut blanks = 0u32;
        let mut truncated = false;
        let mut text_bytes = 0usize;
        for row in filter.data_rows() {
            if !others.passes(model, sheet, row) {
                continue;
            }
            let Shown { text, order } = shown(model, sheet, row, column);
            if text.is_empty() {
                blanks = blanks.saturating_add(1);
                continue;
            }
            if !order.text.contains(&search) {
                continue;
            }
            if let Some(known) = by_text.get(&order.text) {
                if let Some((_, count)) = items.get_mut(known) {
                    *count = count.saturating_add(1);
                }
                continue;
            }
            text_bytes += text.len();
            by_text.insert(order.text.clone(), order.clone());
            items.insert(order, (text, 1));
            while items.len() > MAX_FILTER_ITEMS || text_bytes > MAX_FILTER_LIST_TEXT_BYTES {
                truncated = true;
                let Some((last, (text, _))) = items.pop_last() else {
                    break;
                };
                text_bytes -= text.len();
                by_text.remove(&last.text);
            }
        }
        let (shown_values, blank_shown) = match &criteria {
            FilterCriteria::Values { values, blank } => (
                Some(
                    values
                        .iter()
                        .map(|v| v.to_lowercase())
                        .collect::<HashSet<_>>(),
                ),
                *blank,
            ),
            _ => (None, true),
        };
        let shows = |lower: &str| {
            shown_values
                .as_ref()
                .is_none_or(|values| values.contains(lower))
        };
        Ok(FilterList {
            items: items
                .into_iter()
                .map(|(order, (text, count))| FilterItem {
                    shown: shows(&order.text),
                    text,
                    count,
                })
                .collect(),
            blanks: (blanks > 0 && search.is_empty()).then_some(FilterItem {
                text: String::new(),
                count: blanks,
                shown: blank_shown,
            }),
            truncated,
            custom: false,
        })
    }

    // `rows` (1-based, sorted) of `range` sorted by `key`, as the runs of consecutive rows
    // they fill, each with its first cell and the texts written there; `None` when nothing
    // moves.
    pub(crate) fn sorted_runs(
        &self,
        sheet: SheetId,
        range: Range,
        rows: &[i32],
        key: ColIdx,
        descending: bool,
    ) -> Result<Option<Vec<(CellPos, Vec<Vec<String>>)>>, EngineError> {
        let indices: Vec<RowIdx> = rows.iter().map(|row| row_index(*row)).collect();
        let Some(moved) = self.sorted_rows(sheet, range, &indices, key, descending)? else {
            return Ok(None);
        };
        let mut moved = moved.into_iter();
        Ok(Some(
            runs(rows.iter().copied())
                .into_iter()
                .map(|(first, last)| {
                    let texts = moved.by_ref().take((last - first) as usize + 1).collect();
                    (CellPos::new(row_index(first), range.start.col), texts)
                })
                .collect(),
        ))
    }

    // Excel sorts only the visible data rows of a filter; the rows it hides stay where they
    // are. The sort is remembered in the filter, as Excel does for Reapply.
    pub(crate) fn sort_filter(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        descending: bool,
    ) -> Result<(), EngineError> {
        let filter = self.existing_filter(sheet)?.clone();
        Workbook::column_offset(&filter, col)?;
        let hidden = hidden_rows(self.model.get_model(), sheet)?;
        let visible: Vec<i32> = filter
            .data_rows()
            .filter(|row| !hidden.contains(row))
            .collect();
        if visible.is_empty() {
            return Ok(());
        }
        let sorted = Range::new(
            CellPos::new(
                row_index(filter.first_row + 1),
                col_index(filter.first_column),
            ),
            CellPos::new(row_index(filter.last_row), col_index(filter.last_column)),
        );
        let moved = self.sorted_runs(sheet, sorted, &visible, col, descending)?;
        let mut remembered = filter.clone();
        remembered.sort_state = Some(SortState {
            first_row: filter.first_row + 1,
            first_column: filter.first_column,
            last_row: filter.last_row,
            last_column: filter.last_column,
            conditions: vec![SortCondition {
                first_row: filter.first_row + 1,
                first_column: col_i32(col),
                last_row: filter.last_row,
                last_column: col_i32(col),
                descending,
                attributes: String::new(),
            }],
            attributes: String::new(),
            extensions: String::new(),
        });
        self.as_one_undo_step(|book| {
            if let Some(moved) = &moved {
                for (at, texts) in moved {
                    book.set_inputs(sheet, *at, texts)?;
                }
                book.model.count_moved_edit();
            }
            book.model
                .edit_keeping_cells(|model| model.set_auto_filter(sheet.0, Some(remembered)))
                .map_err(model_error)
        })
    }
}

// Each fill line cut around `skipped` rows (0-based), so a fill touches only the rows
// left.
pub(crate) fn lines_around(
    lines: Vec<(Option<CellPos>, Range)>,
    skipped: &HashSet<u32>,
) -> Vec<(Option<CellPos>, Range)> {
    if skipped.is_empty() {
        return lines;
    }
    lines
        .into_iter()
        .flat_map(|(source, line)| {
            let rows = (line.start.row.get()..=line.end.row.get())
                .filter(|row| !skipped.contains(row))
                .filter_map(|row| i32::try_from(row).ok());
            runs(rows).into_iter().map(move |(first, last)| {
                let row = |index: i32| RowIdx::clamped(i64::from(index));
                (
                    source,
                    Range::new(
                        CellPos::new(row(first), line.start.col),
                        CellPos::new(row(last), line.end.col),
                    ),
                )
            })
        })
        .collect()
}

// The rows of `range` outside `skipped` (0-based), as runs of first and last.
pub(crate) fn rows_around(range: Range, skipped: &HashSet<u32>) -> Vec<(RowIdx, RowIdx)> {
    let rows = (range.start.row.get()..=range.end.row.get())
        .filter(|row| !skipped.contains(row))
        .filter_map(|row| i32::try_from(row).ok());
    runs(rows)
        .into_iter()
        .map(|(first, last)| {
            (
                RowIdx::clamped(i64::from(first)),
                RowIdx::clamped(i64::from(last)),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, FilterList, Range, RowIdx, SheetId};

    use super::MAX_FILTER_LIST_TEXT_BYTES;
    use crate::workbook::{Engine, Workbook};

    const TEXT_BYTES: usize = 32_000;

    fn listed(values: usize) -> FilterList {
        let mut book = Workbook::new_empty().unwrap();
        let mut rows = vec![vec!["Head".to_string()]];
        rows.extend((0..values).map(|i| vec![format!("{i:05}{}", "x".repeat(TEXT_BYTES - 5))]));
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let last = CellPos::new(
            RowIdx::clamped(i64::try_from(values).unwrap()),
            ColIdx::clamped(0),
        );
        book.toggle_auto_filter(SheetId(0), Range::new(CellPos::default(), last))
            .unwrap();
        book.filter_values(SheetId(0), ColIdx::clamped(0), "")
            .unwrap()
    }

    #[test]
    fn a_list_stops_at_its_text_budget_and_says_so() {
        let fitting = MAX_FILTER_LIST_TEXT_BYTES / TEXT_BYTES;
        let at = listed(fitting);
        assert!(!at.truncated);
        assert_eq!(at.items.len(), fitting);
        let past = listed(fitting + 1);
        assert!(past.truncated);
        assert_eq!(past.items.len(), fitting);
        assert!(past.items[0].text.starts_with("00000"));
    }
}
