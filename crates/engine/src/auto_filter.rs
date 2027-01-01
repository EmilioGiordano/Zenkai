// A sheet's AutoFilter lives in the model (`ironcalc::base::types::AutoFilter`), with the
// rows it hides listed apart from rows hidden by hand, which show once it applies or ends.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};

use ironcalc::base::cell::CellValue;
use ironcalc::base::locale::Locale;
use ironcalc::base::types::{
    AutoFilter, Cell, CellType, FilterColumn, FilterCriteria, SortCondition, SortState, Worksheet,
};
use ironcalc::base::{Model, UserModel};
use zenkai_types::{
    CellPos, ColIdx, ColumnCriteria, FilterItem, FilterList, FilterView, MAX_FILTER_ITEMS, Range,
    RowIdx, SheetId, ShownValues,
};

use crate::date_names::names_of;
use crate::error::EngineError;
use crate::filter_criteria::{
    CriteriaRead, MAX_STRING_MEMO_BYTES, RowCriteria, has_style, shown_text,
};
use crate::per_string::PerString;
use crate::row_split::over_listed_rows;
use crate::workbook::{Workbook, col_i32, row_i32};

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

pub(crate) fn worksheet<'a>(
    model: &'a Model,
    sheet: SheetId,
) -> Result<&'a Worksheet, EngineError> {
    model
        .workbook
        .worksheet(sheet.0)
        .map_err(|_| EngineError::UnknownSheet(sheet))
}

fn slice_in(sorted: &[i32], rows: RangeInclusive<i32>) -> &[i32] {
    if rows.is_empty() {
        return &[];
    }
    let start = sorted.partition_point(|row| row < rows.start());
    let end = sorted.partition_point(|row| row <= rows.end());
    &sorted[start..end]
}

// The bytes of the texts a filter list holds at most, each held three times while the list
// is built: as shown, ignoring case, and in the index by text. Excel's 10,000 items with
// labels of 255 bytes, longer than any column shows, take 2.5 MB.
const MAX_FILTER_LIST_TEXT_BYTES: usize = 4 * 1024 * 1024;
// Above this many row-by-column checks on open, kept_rows is kept as read without narrowing.
const MAX_NARROW_CHECKS: u64 = 1_000_000;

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
    // What the grid shows instead, in a language other than English.
    label: Option<String>,
    order: ItemOrder,
}

// The text with the names of `locale`, when they change it. Only a word can be a name.
fn label(model: &Model, cell: &Cell, text: &str, locale: Option<&Locale>) -> Option<String> {
    let locale = locale?;
    if cell.get_type() != CellType::Number || !text.contains(char::is_alphabetic) {
        return None;
    }
    // A cell that cannot be read was told when its text was.
    let label = model
        .get_formatted_value_of_with_locale(cell, locale)
        .ok()?;
    (label != text).then_some(label)
}

// Read as the grid reads a cell, so the list shows what the cells show.
fn shown(
    model: &Model,
    sheet: SheetId,
    (row, column): (i32, i32),
    cell: &Cell,
    locale: Option<&Locale>,
) -> Shown {
    let readable = has_style(model, cell.get_style());
    let text = shown_text(model, cell, row, column);
    let (rank, number) = if !readable || matches!(cell.get_type(), CellType::ErrorValue) {
        (3, 0.0)
    } else if matches!(cell, Cell::SharedString { .. }) {
        (1, 0.0)
    } else {
        match model.get_cell_value_by_index(sheet.0, row, column) {
            Ok(CellValue::Number(number)) => (0, number),
            Ok(CellValue::Boolean(value)) => (2, f64::from(u8::from(value))),
            _ => (1, 0.0),
        }
    };
    Shown {
        order: ItemOrder {
            rank,
            number,
            text: text.to_lowercase(),
        },
        label: label(model, cell, &text, locale),
        text,
    }
}

struct ListedItem {
    text: String,
    label: Option<String>,
    rows: u32,
}

impl ListedItem {
    fn text_bytes(&self) -> usize {
        self.text.len() + self.label.as_ref().map_or(0, String::len)
    }
}

// The items of a column's list as its rows are read, the first MAX_FILTER_ITEMS in Excel's
// order that fit the text budget.
struct ListedItems {
    // Lowercase; items that do not contain it are left out.
    search: String,
    items: BTreeMap<ItemOrder, ListedItem>,
    by_text: HashMap<String, ItemOrder>,
    blanks: u32,
    text_bytes: usize,
    truncated: bool,
}

impl ListedItems {
    fn searching(search: &str) -> ListedItems {
        ListedItems {
            search: search.to_lowercase(),
            items: BTreeMap::new(),
            by_text: HashMap::new(),
            blanks: 0,
            text_bytes: 0,
            truncated: false,
        }
    }

    fn add_blanks(&mut self, count: u32) {
        self.blanks = self.blanks.saturating_add(count);
    }

    fn add(&mut self, Shown { text, label, order }: Shown) {
        if text.is_empty() {
            self.add_blanks(1);
            return;
        }
        let found = self.search.is_empty()
            || match &label {
                Some(label) => label.to_lowercase().contains(&self.search),
                None => order.text.contains(&self.search),
            };
        if !found || self.count_again(&order.text, label.as_deref(), 1) {
            return;
        }
        let item = ListedItem {
            text,
            label,
            rows: 1,
        };
        self.text_bytes += item.text_bytes();
        self.by_text.insert(order.text.clone(), order.clone());
        self.items.insert(order, item);
        while self.items.len() > MAX_FILTER_ITEMS || self.text_bytes > MAX_FILTER_LIST_TEXT_BYTES {
            self.truncated = true;
            let Some((last, item)) = self.items.pop_last() else {
                break;
            };
            self.text_bytes -= item.text_bytes();
            self.by_text.remove(&last.text);
        }
    }

    // Whether the lowercase text has an item, which then counts `count` more rows. One English
    // text can be two names, as the J of January and June is E and J in Spanish: then the item
    // keeps the English one. Its label stays in `text_bytes`, so a cut list takes nothing back.
    fn count_again(&mut self, lower: &str, label: Option<&str>, count: u32) -> bool {
        let Some(known) = self.by_text.get(lower) else {
            return false;
        };
        if let Some(item) = self.items.get_mut(known) {
            item.rows = item.rows.saturating_add(count);
            if item.label.as_deref() != label {
                item.label = None;
            }
        }
        true
    }

    // A search reads only the cells that match it, and others can hold the same English text
    // under another name.
    fn needs_every_cell(&self) -> bool {
        !self.search.is_empty() && self.items.values().any(|item| item.label.is_some())
    }

    // Counts the rows of each shared string after its first.
    fn add_repeats(&mut self, strings: &[String], repeats: &mut PerString<u32>) {
        for (string, rows) in repeats.drain() {
            let more = rows.saturating_sub(1);
            let Some(text) = strings.get(string).filter(|_| more > 0) else {
                continue;
            };
            if text.is_empty() {
                self.add_blanks(more);
            } else {
                // Without an item its text does not match the search, or it was cut.
                self.count_again(&text.to_lowercase(), None, more);
            }
        }
    }
}

// A file does not say which criterion hid a row, so the kept rules of each filter are
// taken to hide the rows it hides that every list of values lets through, read from the
// values the file stores, the ones Excel filtered by.
pub(crate) fn narrow_kept_rows(model: &mut Model, cancel: &AtomicBool) -> Result<(), EngineError> {
    for index in 0..model.workbook.worksheets.len() {
        let Some(filter) = &model.workbook.worksheets[index].auto_filter else {
            continue;
        };
        if !filter.has_kept_rules() {
            continue;
        }
        let value_columns = filter
            .columns
            .iter()
            .filter(|column| matches!(column.criteria, FilterCriteria::Values { .. }))
            .count();
        if value_columns == 0 {
            continue;
        }
        let checks = u64::try_from(filter.kept_rows.len())
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::try_from(value_columns).unwrap_or(u64::MAX));
        if checks > MAX_NARROW_CHECKS {
            tracing::warn!(
                sheet = %model.workbook.worksheets[index].name,
                checks,
                limit = MAX_NARROW_CHECKS,
                "too many rows to narrow; the filter's kept rules keep every hidden row"
            );
            continue;
        }
        let sheet_data = &model.workbook.worksheets[index].sheet_data;
        let values = RowCriteria::of(filter, CriteriaRead::Values);
        let mut tester = values.tester(model, sheet_data, filter.kept_rows.len());
        let mut kept = Vec::new();
        for &row in &filter.kept_rows {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            if tester.passes(row) {
                kept.push(row);
            }
        }
        if let Some(filter) = &mut model.workbook.worksheets[index].auto_filter {
            filter.kept_rows = kept;
        }
    }
    Ok(())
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
    tracing::info_span!("filter_set_auto_filter")
        .in_scope(|| model.set_auto_filter(sheet.0, filter))?;
    tracing::info_span!("filter_hide_rows")
        .in_scope(|| model.set_scattered_rows_hidden(sheet.0, rows))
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

struct Refiltered {
    filter: AutoFilter,
    changes: Vec<(i32, bool)>,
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
        let _span = tracing::info_span!("filter_write").entered();
        let written = self.model.edit_keeping_cells(|model| {
            model.begin_edit_group()?;
            let written = put_filter(model, sheet, filter, rows);
            let ended = tracing::info_span!("filter_recalc").in_scope(|| model.end_edit_group());
            written.and(ended)
        });
        self.model.invalidate_hidden_rows(sheet);
        written
            .map_err(model_error)
            .inspect(|()| self.model.count_style_edit())
    }

    // As in Excel, a filter that starts to apply or ends shows the rows hidden by hand that it
    // does not reject; from one set of criteria to another they stay hidden.
    fn refilter(
        &mut self,
        sheet: SheetId,
        filter: AutoFilter,
        cancel: &AtomicBool,
    ) -> Result<(), EngineError> {
        let Refiltered { filter, changes } = self.refiltered(sheet, filter, cancel)?;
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
        let Refiltered { filter, changes } =
            self.refiltered(sheet, filter, &AtomicBool::new(false))?;
        let written = self
            .model
            .edit_keeping_cells(|model| put_filter(model, sheet, Some(filter), &changes));
        self.model.invalidate_hidden_rows(sheet);
        written
            .map_err(model_error)
            .inspect(|()| self.model.count_style_edit())
    }

    fn refiltered(
        &self,
        sheet: SheetId,
        mut filter: AutoFilter,
        cancel: &AtomicBool,
    ) -> Result<Refiltered, EngineError> {
        let _span = tracing::info_span!("filter_scan").entered();
        if !filter.has_kept_rules() {
            filter.kept_rows.clear();
        }
        let ws = worksheet(self.model.get_model(), sheet)?;
        let applied = ws
            .auto_filter
            .as_ref()
            .is_some_and(AutoFilter::has_criteria);
        let keeps_by_hand = applied == filter.has_criteria();
        let hidden = ws.hidden_rows();
        let failing = self.failing_rows(ws, &filter, cancel)?;
        let data_rows = filter.data_rows();
        let mut hidden = slice_in(&hidden, data_rows.clone()).iter().peekable();
        let mut filtered = slice_in(&filter.filtered_rows, data_rows.clone())
            .iter()
            .peekable();
        let mut failing_next = failing.iter().peekable();
        let mut changes = Vec::new();
        let mut filtered_rows = Vec::with_capacity(failing.len());
        for row in data_rows {
            let hidden_now = hidden.next_if_eq(&&row).is_some();
            let by_filter = filtered.next_if_eq(&&row).is_some();
            let by_hand = keeps_by_hand && hidden_now && !by_filter;
            let fails = failing_next.next_if_eq(&&row).is_some();
            if fails && !by_hand {
                filtered_rows.push(row);
            }
            if (by_hand || fails) != hidden_now {
                changes.push((row, by_hand || fails));
            }
        }
        filter.filtered_rows = filtered_rows;
        Ok(Refiltered { filter, changes })
    }

    // The data rows `filter`'s criteria reject, in order.
    fn failing_rows(
        &self,
        ws: &Worksheet,
        filter: &AutoFilter,
        cancel: &AtomicBool,
    ) -> Result<Vec<i32>, EngineError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let criteria = RowCriteria::of(filter, CriteriaRead::All);
        if criteria.pass_every_row() {
            return Ok(Vec::new());
        }
        let model = self.model.get_model();
        let rows: Vec<i32> = filter.data_rows().collect();
        let shares = over_listed_rows(&rows, |rows| {
            let mut tester = criteria.tester(model, &ws.sheet_data, rows.len());
            let mut failing = Vec::new();
            for &row in rows {
                if cancel.load(Ordering::Relaxed) {
                    return Err(EngineError::Cancelled);
                }
                if !tester.passes(row) {
                    failing.push(row);
                }
            }
            Ok(failing)
        });
        Ok(shares.into_iter().collect::<Result<Vec<_>, _>>()?.concat())
    }

    fn skipped_span(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<Option<RangeInclusive<i32>>, EngineError> {
        let Some(filter) = self.sheet_filter(sheet)? else {
            return Ok(None);
        };
        let first = (*filter.data_rows().start()).max(row_i32(range.start.row));
        let last = (*filter.data_rows().end()).min(row_i32(range.end.row));
        if filter.filtered_rows.is_empty() || first > last {
            return Ok(None);
        }
        Ok(Some(first..=last))
    }

    // The rows of `range` an edit over it skips: in a filter that hides rows, as in Excel,
    // every hidden row of its data, the ones hidden by hand too. 0-based. Read by the
    // Fill Series dialog so its seed checks skip the same rows the engine will.
    pub fn skipped_rows(&self, sheet: SheetId, range: Range) -> Result<HashSet<u32>, EngineError> {
        let Some(span) = self.skipped_span(sheet, range)? else {
            return Ok(HashSet::new());
        };
        self.model.with_hidden_rows(sheet, |hidden| {
            slice_in(hidden, span)
                .iter()
                .filter_map(|row| u32::try_from(*row - 1).ok())
                .collect()
        })
    }

    // The parts of `areas` an edit over them writes, around the rows it skips.
    pub fn areas_around_skipped(
        &self,
        sheet: SheetId,
        areas: &[Range],
    ) -> Result<Vec<Range>, EngineError> {
        let mut written = Vec::new();
        for area in areas {
            let skipped = self.skipped_rows(sheet, *area)?;
            let parts = lines_around(vec![(None, *area)], &skipped);
            written.extend(parts.into_iter().map(|(_, part)| part));
        }
        Ok(written)
    }

    // Excel refuses to paste over rows a filter hides: they would land in the hidden rows.
    pub(crate) fn check_paste_rows(
        &self,
        sheet: SheetId,
        target: Range,
    ) -> Result<(), EngineError> {
        let Some(span) = self.skipped_span(sheet, target)? else {
            return Ok(());
        };
        if self
            .model
            .with_hidden_rows(sheet, |hidden| !slice_in(hidden, span).is_empty())?
        {
            return Err(EngineError::FilteredPaste);
        }
        Ok(())
    }

    // The rows the filter lists are hidden: the model shows none without leaving the list.
    pub(crate) fn auto_filter(&self, sheet: SheetId) -> Option<FilterView> {
        let filter = self.sheet_filter(sheet).ok()??;
        let data_rows = filter.data_rows();
        let total = u32::try_from(filter.last_row - filter.first_row).unwrap_or(0);
        let hidden_data = self
            .model
            .with_hidden_rows(sheet, |hidden| slice_in(hidden, data_rows).len())
            .ok()?;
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
        self.set_column_filter_cancellable(sheet, col, shown, &AtomicBool::new(false))
    }

    pub fn set_column_filter_cancellable(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        shown: Option<ShownValues>,
        cancel: &AtomicBool,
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
        self.refilter(sheet, filter, cancel)
    }

    // Excel's Clear: every criterion goes, the buttons stay.
    pub(crate) fn clear_filters(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        let mut filter = self.existing_filter(sheet)?.clone();
        for column in &mut filter.columns {
            column.criteria = FilterCriteria::None;
        }
        filter.columns.retain(|c| c.hidden_button || !c.show_button);
        self.refilter(sheet, filter, &AtomicBool::new(false))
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
        self.filter_values_within(MAX_STRING_MEMO_BYTES, sheet, col, search)
    }

    fn filter_values_within(
        &self,
        string_bytes: usize,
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
        let sheet_data = &worksheet(model, sheet)?.sheet_data;
        let other_columns = RowCriteria::of(filter, CriteriaRead::AllBut(offset));
        let data_rows = filter.data_rows().count();
        let mut others = other_columns.tester(model, sheet_data, data_rows);
        let column = filter.first_column + offset;
        let strings = &model.workbook.shared_strings;
        let keeps_strings = strings.len() <= string_bytes / size_of::<u32>();
        // The rows each shared string is in.
        let mut repeats: PerString<u32> = PerString::new(strings.len(), data_rows);
        let mut list = ListedItems::searching(search);
        let names = names_of(self.display_language);
        for row in filter.data_rows() {
            if !others.passes(row) {
                continue;
            }
            let cell = match sheet_data.get(row, column) {
                None | Some(Cell::EmptyCell { .. }) => {
                    list.add_blanks(1);
                    continue;
                }
                Some(cell) => cell,
            };
            // A list that was cut may take a string back, so then every row is read.
            if let Cell::SharedString { si, s } = cell
                && keeps_strings
                && !list.truncated
                && has_style(model, *s)
                && let Some(rows) = usize::try_from(*si).ok().and_then(|at| repeats.get_mut(at))
            {
                *rows = rows.saturating_add(1);
                if *rows > 1 {
                    continue;
                }
            }
            let was_cut = list.truncated;
            list.add(shown(model, sheet, (row, column), cell, names));
            if list.truncated && !was_cut {
                list.add_repeats(strings, &mut repeats);
            }
        }
        list.add_repeats(strings, &mut repeats);
        if list.needs_every_cell() {
            for item in list.items.values_mut() {
                item.rows = 0;
            }
            let mut others = other_columns.tester(model, sheet_data, data_rows);
            for row in filter.data_rows() {
                if let Some(cell) = sheet_data.get(row, column)
                    && others.passes(row)
                {
                    let Shown { label, order, .. } =
                        shown(model, sheet, (row, column), cell, names);
                    list.count_again(&order.text, label.as_deref(), 1);
                }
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
            items: list
                .items
                .into_iter()
                .map(|(order, item)| FilterItem {
                    shown: shows(&order.text),
                    text: item.text,
                    label: item.label,
                    count: item.rows,
                })
                .collect(),
            blanks: (list.blanks > 0 && list.search.is_empty()).then_some(FilterItem {
                text: String::new(),
                label: None,
                count: list.blanks,
                shown: blank_shown,
            }),
            truncated: list.truncated,
            custom: false,
        })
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
        let hidden = worksheet(self.model.get_model(), sheet)?.hidden_rows();
        let mut visible: Vec<RowIdx> = filter
            .data_rows()
            .filter(|row| hidden.binary_search(row).is_err())
            .map(row_index)
            .collect();
        if visible.is_empty() {
            return Ok(());
        }
        let data_rows = Range::new(
            CellPos::new(
                row_index(filter.first_row + 1),
                col_index(filter.first_column),
            ),
            CellPos::new(row_index(filter.last_row), col_index(filter.last_column)),
        );
        let sorted = self.sorted_range(sheet, data_rows, col)?;
        let moved = match sorted {
            Some(range) => {
                visible.retain(|row| *row <= range.end.row);
                self.sorted_moves(sheet, range, &visible, col, descending)?
                    .map(|moves| (range, moves))
            }
            None => None,
        };
        let skipped: HashSet<u32> = hidden
            .iter()
            .filter_map(|row| u32::try_from(*row - 1).ok())
            .collect();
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
            if let Some((range, moves)) = moved {
                book.apply_row_moves(sheet, range, &moves, &skipped)?;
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
    use std::sync::atomic::AtomicBool;

    use ironcalc::base::Model;
    use ironcalc::base::types::{AutoFilter, FilterColumn, FilterCriteria, Row};
    use zenkai_types::{CellPos, ColIdx, FilterList, Range, RowIdx, SheetId, ShownValues};

    use super::{MAX_FILTER_LIST_TEXT_BYTES, MAX_NARROW_CHECKS, narrow_kept_rows};
    use crate::error::EngineError;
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

    #[test]
    fn a_list_that_does_not_count_by_string_says_the_same() {
        let sheet = SheetId(0);
        let mut book = Workbook::new_empty().unwrap();
        let texts = ["Lima", "lima", "", "Quito", "Lima", "7", "Quito"];
        let rows: Vec<Vec<String>> = (0..60)
            .map(|row| vec![texts[row % texts.len()].to_string(), (row % 4).to_string()])
            .collect();
        book.set_inputs(sheet, CellPos::default(), &rows).unwrap();
        let last = CellPos::new(RowIdx::clamped(59), ColIdx::clamped(1));
        book.toggle_auto_filter(sheet, Range::new(CellPos::default(), last))
            .unwrap();
        let shown = ShownValues {
            values: vec!["1".to_string(), "2".to_string()],
            blanks: false,
        };
        book.set_column_filter(sheet, ColIdx::clamped(1), Some(shown))
            .unwrap();
        let strings = book.model.get_model().workbook.shared_strings.len();
        let at_limit = strings * size_of::<u32>();
        for search in ["", "li"] {
            let list = |bytes| {
                book.filter_values_within(bytes, sheet, ColIdx::clamped(0), search)
                    .unwrap()
            };
            let counted = list(at_limit);
            assert!(counted.items.iter().any(|item| item.count > 1));
            assert_eq!(list(at_limit - 1), counted);
            assert_eq!(list(0), counted);
        }
    }

    // One kept rule on column 0 plus `value_columns` blank-allowing value lists; row 2 holds
    // "drop" in column 2 (offset 1), so narrowing drops row 2 while empty cells pass fast.
    fn sparse_blank_model(hidden_rows: usize, value_columns: usize) -> Model<'static> {
        let mut model = Model::new_empty("narrow", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 2, 2, "drop".to_string()).unwrap();
        let last_row = i32::try_from(hidden_rows + 1).unwrap();
        let last_column = i32::try_from(value_columns + 1).unwrap();
        let mut columns = Vec::with_capacity(value_columns + 1);
        columns.push(FilterColumn {
            column: 0,
            criteria: FilterCriteria::Kept("<top10/>".to_string()),
            hidden_button: false,
            show_button: true,
        });
        for offset in 1..=value_columns {
            let values = if offset == 1 {
                vec!["keep".to_string()]
            } else {
                Vec::new()
            };
            columns.push(FilterColumn {
                column: i32::try_from(offset).unwrap(),
                criteria: FilterCriteria::Values {
                    values,
                    blank: true,
                },
                hidden_button: false,
                show_button: true,
            });
        }
        let kept_rows: Vec<i32> = (2..=last_row).collect();
        model.workbook.worksheets[0].auto_filter = Some(AutoFilter {
            first_row: 1,
            first_column: 1,
            last_row,
            last_column,
            columns,
            filtered_rows: kept_rows.clone(),
            kept_rows,
            sort_state: None,
            extensions: String::new(),
        });
        model
    }

    fn kept_rows<'a>(model: &'a Model<'_>) -> &'a [i32] {
        &model.workbook.worksheets[0]
            .auto_filter
            .as_ref()
            .unwrap()
            .kept_rows
    }

    #[test]
    fn narrow_kept_rows_stops_above_its_check_bound_and_honours_cancel() {
        let cols: usize = 1_000;
        let fitting_rows = usize::try_from(MAX_NARROW_CHECKS).unwrap() / cols;

        let mut at = sparse_blank_model(fitting_rows, cols);
        narrow_kept_rows(&mut at, &AtomicBool::new(false)).unwrap();
        let kept = kept_rows(&at);
        assert_eq!(kept.len(), fitting_rows - 1);
        assert!(!kept.contains(&2));

        let mut past = sparse_blank_model(fitting_rows + 1, cols);
        narrow_kept_rows(&mut past, &AtomicBool::new(false)).unwrap();
        let kept = kept_rows(&past);
        assert_eq!(kept.len(), fitting_rows + 1);
        assert!(kept.contains(&2));

        let mut cancelled = sparse_blank_model(fitting_rows, cols);
        assert!(matches!(
            narrow_kept_rows(&mut cancelled, &AtomicBool::new(true)),
            Err(EngineError::Cancelled)
        ));
        assert_eq!(kept_rows(&cancelled).len(), fitting_rows);
    }

    #[test]
    fn cancelling_a_column_filter_leaves_the_sheet_untouched() {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        let data = vec![
            vec!["Head".to_string()],
            vec!["x".to_string()],
            vec!["y".to_string()],
        ];
        book.set_inputs(sheet, CellPos::default(), &data).unwrap();
        book.toggle_auto_filter(sheet, Range::parse_a1("A1:A3").unwrap())
            .unwrap();
        let result = book.set_column_filter_cancellable(
            sheet,
            ColIdx::clamped(0),
            Some(ShownValues {
                values: vec!["x".to_string()],
                blanks: false,
            }),
            &AtomicBool::new(true),
        );
        assert!(matches!(result, Err(EngineError::Cancelled)));
        let view = book.auto_filter(sheet).unwrap();
        assert!(!view.is_filtering());
        assert_eq!((view.found, view.total), (2, 2));
    }

    #[test]
    fn duplicate_row_entries_follow_first_entry_wins_and_cache_across_cell_edits() {
        let mut model = Model::new_empty("dup", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 1, 1, "Head".to_string()).unwrap();
        model.set_user_input(0, 2, 1, "a".to_string()).unwrap();
        model.set_user_input(0, 3, 1, "b".to_string()).unwrap();
        model.set_user_input(0, 4, 1, "c".to_string()).unwrap();
        let row_entry = |r: i32, hidden: bool| Row {
            height: 15.0,
            has_height: true,
            r,
            custom_format: false,
            custom_height: false,
            s: 0,
            hidden,
        };
        model.workbook.worksheets[0].rows =
            vec![row_entry(3, false), row_entry(3, true), row_entry(4, true)];
        model.workbook.worksheets[0].auto_filter = Some(AutoFilter {
            first_row: 1,
            first_column: 1,
            last_row: 4,
            last_column: 1,
            columns: vec![FilterColumn {
                column: 0,
                criteria: FilterCriteria::Values {
                    values: vec!["a".to_string(), "b".to_string()],
                    blank: false,
                },
                hidden_button: false,
                show_button: true,
            }],
            filtered_rows: vec![4],
            kept_rows: Vec::new(),
            sort_state: None,
            extensions: String::new(),
        });
        let mut book = Workbook::from_book(model.workbook).unwrap();
        let sheet = SheetId(0);
        let view = book.auto_filter(sheet).unwrap();
        assert_eq!((view.found, view.total), (2, 3));
        assert!(book.model.has_cached_hidden_rows(sheet));

        let skipped = book
            .skipped_rows(sheet, Range::parse_a1("A1:A4").unwrap())
            .unwrap();
        assert_eq!(skipped.len(), 1);
        assert!(skipped.contains(&3));
        assert!(!skipped.contains(&2));

        book.set_input(sheet, CellPos::parse_a1("B2").unwrap(), "edit")
            .unwrap();
        assert!(book.model.has_cached_hidden_rows(sheet));

        book.set_rows_hidden(sheet, Range::parse_a1("A2:A2").unwrap(), true)
            .unwrap();
        assert!(!book.model.has_cached_hidden_rows(sheet));
        assert_eq!(book.auto_filter(sheet).unwrap().found, 1);
        assert!(book.model.has_cached_hidden_rows(sheet));

        book.undo().unwrap();
        assert!(!book.model.has_cached_hidden_rows(sheet));
        assert_eq!(book.auto_filter(sheet).unwrap().found, 2);
    }
}
