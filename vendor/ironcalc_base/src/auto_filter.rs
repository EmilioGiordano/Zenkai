use std::borrow::Cow;
use std::ops::RangeInclusive;

use bitcode::{Decode, Encode};

use crate::constants::{self, LAST_COLUMN, LAST_ROW};
use crate::expressions::utils::{is_valid_column_number, is_valid_row};
use crate::types::{
    AutoFilter, FilterColumn, FilterCriteria, Row, SortCondition, SortState, Worksheet,
};

/// Rows or columns inserted or deleted, `at` being the first one (1-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineMove {
    Insert { at: i32, count: i32 },
    Delete { at: i32, count: i32 },
}

impl LineMove {
    /// Where a row or column ends up, `None` if it was deleted.
    pub(crate) fn index(self, index: i32) -> Option<i32> {
        match self {
            LineMove::Insert { at, count } if index >= at => Some(index + count),
            LineMove::Delete { at, count } if index >= at + count => Some(index - count),
            LineMove::Delete { at, .. } if index >= at => None,
            _ => Some(index),
        }
    }

    /// What a range from `first` to `last` becomes, as a reference in a formula would:
    /// rows inserted inside it widen it, deleted ones narrow it. `None` once nothing of it
    /// is left in the sheet, whose last line is `limit`.
    pub(crate) fn span(self, first: i32, last: i32, limit: i32) -> Option<(i32, i32)> {
        let (first, last) = match self {
            LineMove::Insert { at, count } if at <= first => (first + count, last + count),
            LineMove::Insert { at, count } if at <= last => (first, last + count),
            LineMove::Insert { .. } => (first, last),
            LineMove::Delete { at, .. } => (
                self.index(first).unwrap_or(at),
                self.index(last).unwrap_or(at - 1),
            ),
        };
        let last = last.min(limit);
        (first <= last).then_some((first, last))
    }
}

impl AutoFilter {
    /// Whether some column hides rows.
    pub fn has_criteria(&self) -> bool {
        self.columns
            .iter()
            .any(|column| column.criteria != FilterCriteria::None)
    }

    /// Whether some column holds a rule kept from the file.
    pub fn has_kept_rules(&self) -> bool {
        self.columns
            .iter()
            .any(|column| matches!(column.criteria, FilterCriteria::Kept(_)))
    }

    /// The rows below the header.
    pub fn data_rows(&self) -> RangeInclusive<i32> {
        self.first_row + 1..=self.last_row
    }

    /// Whether the filter hid `row`.
    pub fn is_filtered(&self, row: i32) -> bool {
        self.filtered_rows.binary_search(&row).is_ok()
    }

    /// Whether the range, its columns and its sort are inside the sheet, and the columns
    /// and both lists of rows sorted, unique and inside the range.
    pub fn is_valid(&self) -> bool {
        // The width is only computed once the columns are known to be in the sheet.
        if !is_area(
            self.first_row,
            self.first_column,
            self.last_row,
            self.last_column,
        ) {
            return false;
        }
        let width = self.last_column - self.first_column + 1;
        self.sort_state.as_ref().is_none_or(SortState::is_valid)
            && self
                .columns
                .iter()
                .all(|column| (0..width).contains(&column.column))
            && self.columns.windows(2).all(|w| w[0].column < w[1].column)
            && self.are_data_rows(&self.filtered_rows)
            && self.are_data_rows(&self.kept_rows)
    }

    fn are_data_rows(&self, rows: &[i32]) -> bool {
        rows.iter().all(|row| self.data_rows().contains(row))
            && rows.windows(2).all(|w| w[0] < w[1])
    }

    /// Whether both have the same frame, whatever rows they list.
    pub(crate) fn has_frame_of(&self, other: &AutoFilter) -> bool {
        // Destructured whole, so a field added later must be placed here.
        let AutoFilter {
            first_row,
            first_column,
            last_row,
            last_column,
            columns,
            filtered_rows: _,
            kept_rows: _,
            sort_state,
            extensions,
        } = self;
        *first_row == other.first_row
            && *first_column == other.first_column
            && *last_row == other.last_row
            && *last_column == other.last_column
            && *columns == other.columns
            && *sort_state == other.sort_state
            && *extensions == other.extensions
    }

    /// The filter without its lists of rows.
    pub(crate) fn frame(&self) -> AutoFilter {
        AutoFilter {
            first_row: self.first_row,
            first_column: self.first_column,
            last_row: self.last_row,
            last_column: self.last_column,
            columns: self.columns.clone(),
            filtered_rows: Vec::new(),
            kept_rows: Vec::new(),
            sort_state: self.sort_state.clone(),
            extensions: self.extensions.clone(),
        }
    }

    /// The filter once rows moved; `None` when every row of it was deleted.
    pub fn with_rows_moved(&self, moved: LineMove) -> Option<AutoFilter> {
        let (first_row, last_row) = moved.span(self.first_row, self.last_row, LAST_ROW)?;
        let rows_moved = |rows: &[i32]| -> Vec<i32> {
            rows.iter()
                .filter_map(|row| moved.index(*row))
                .filter(|row| (first_row + 1..=last_row).contains(row))
                .collect()
        };
        let sort_state = self
            .sort_state
            .as_ref()
            .and_then(|state| state.with_rows_moved(moved));
        Some(AutoFilter {
            first_row,
            last_row,
            filtered_rows: rows_moved(&self.filtered_rows),
            kept_rows: rows_moved(&self.kept_rows),
            sort_state,
            ..self.frame()
        })
    }

    /// The filter once columns moved; `None` when every column of it was deleted. The
    /// criteria of a deleted column go with it, as in Excel, and with the last criteria
    /// the rows the filter hid.
    pub fn with_columns_moved(&self, moved: LineMove) -> Option<AutoFilter> {
        let (first_column, last_column) =
            moved.span(self.first_column, self.last_column, LAST_COLUMN)?;
        let columns = self
            .columns
            .iter()
            .filter_map(|column| {
                let index = moved.index(self.first_column + column.column)?;
                (first_column..=last_column)
                    .contains(&index)
                    .then(|| FilterColumn {
                        column: index - first_column,
                        ..column.clone()
                    })
            })
            .collect();
        let sort_state = self
            .sort_state
            .as_ref()
            .and_then(|state| state.with_columns_moved(moved));
        let mut filter = AutoFilter {
            first_column,
            last_column,
            columns,
            sort_state,
            ..self.frame()
        };
        if filter.has_criteria() {
            filter.filtered_rows.clone_from(&self.filtered_rows);
        }
        if filter.has_kept_rules() {
            filter.kept_rows.clone_from(&self.kept_rows);
        }
        Some(filter)
    }
}

/// What a step of the history stores of each side of a sheet's filter without its lists of
/// rows: nothing when the step changes only the lists, the frame being the one the sheet's
/// filter holds on both sides.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub(crate) enum FilterFrames {
    Same,
    Changed {
        old_value: Option<Box<AutoFilter>>,
        new_value: Option<Box<AutoFilter>>,
    },
}

impl FilterFrames {
    pub(crate) fn between(old: Option<&AutoFilter>, new: Option<&AutoFilter>) -> FilterFrames {
        match (old, new) {
            (Some(old), Some(new)) if old.has_frame_of(new) => FilterFrames::Same,
            _ => FilterFrames::Changed {
                old_value: old.map(|filter| Box::new(filter.frame())),
                new_value: new.map(|filter| Box::new(filter.frame())),
            },
        }
    }

    /// The frame before the step, `current` being the filter after it.
    pub(crate) fn before<'a>(&'a self, current: Option<&'a AutoFilter>) -> Option<&'a AutoFilter> {
        match self {
            FilterFrames::Same => current,
            FilterFrames::Changed { old_value, .. } => old_value.as_deref(),
        }
    }

    /// The frame after the step, `current` being the filter before it.
    pub(crate) fn after<'a>(&'a self, current: Option<&'a AutoFilter>) -> Option<&'a AutoFilter> {
        match self {
            FilterFrames::Same => current,
            FilterFrames::Changed { new_value, .. } => new_value.as_deref(),
        }
    }

    /// Whether the step applies a filter where none was, or leaves none applied.
    pub(crate) fn start_or_end_filtering(&self) -> bool {
        let filtering =
            |side: &Option<Box<AutoFilter>>| side.as_deref().is_some_and(AutoFilter::has_criteria);
        match self {
            FilterFrames::Same => false,
            FilterFrames::Changed {
                old_value,
                new_value,
            } => filtering(old_value) != filtering(new_value),
        }
    }

    pub(crate) fn are_valid(&self) -> bool {
        match self {
            FilterFrames::Same => true,
            FilterFrames::Changed {
                old_value,
                new_value,
            } => [old_value, new_value]
                .into_iter()
                .all(|filter| filter.as_deref().is_none_or(AutoFilter::is_valid)),
        }
    }
}

/// What a step of the history stores of a filter's lists of rows: the rows whose place in
/// each list the step changes, the same both ways.
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub(crate) struct FlippedRows {
    pub(crate) filtered: Vec<i32>,
    pub(crate) kept: Vec<i32>,
}

impl FlippedRows {
    pub(crate) fn between(old: Option<&AutoFilter>, new: Option<&AutoFilter>) -> FlippedRows {
        FlippedRows {
            filtered: in_one_of(filtered_of(old), filtered_of(new)),
            kept: in_one_of(kept_of(old), kept_of(new)),
        }
    }

    /// `frame`, a side of the step without its lists, with the lists of `current`, the
    /// other side, flipped. Rows outside the frame's data are left out.
    pub(crate) fn applied(
        &self,
        frame: Option<&AutoFilter>,
        current: Option<&AutoFilter>,
    ) -> Option<AutoFilter> {
        let mut filter = frame?.frame();
        let data_rows = filter.data_rows();
        let lists = |list: &[i32], flipped: &[i32]| -> Vec<i32> {
            in_one_of(list, flipped)
                .into_iter()
                .filter(|row| data_rows.contains(row))
                .collect()
        };
        filter.filtered_rows = lists(filtered_of(current), &self.filtered);
        filter.kept_rows = lists(kept_of(current), &self.kept);
        Some(filter)
    }

    /// Whether both lists are sorted and unique, as `applied` needs them.
    pub(crate) fn is_valid(&self) -> bool {
        self.filtered.windows(2).all(|w| w[0] < w[1]) && self.kept.windows(2).all(|w| w[0] < w[1])
    }
}

fn filtered_of(filter: Option<&AutoFilter>) -> &[i32] {
    filter.map_or(&[][..], |filter| filter.filtered_rows.as_slice())
}

fn kept_of(filter: Option<&AutoFilter>) -> &[i32] {
    filter.map_or(&[][..], |filter| filter.kept_rows.as_slice())
}

/// The rows of exactly one of two sorted lists, sorted.
fn in_one_of(a: &[i32], b: &[i32]) -> Vec<i32> {
    let mut rows = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => {
                rows.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                rows.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    rows.extend_from_slice(&a[i..]);
    rows.extend_from_slice(&b[j..]);
    rows
}

/// A list of rows asked about in ascending order, in one walk over it.
pub(crate) struct ListedRows<'a> {
    rows: Cow<'a, [i32]>,
    at: usize,
}

impl<'a> ListedRows<'a> {
    pub(crate) fn of(rows: &'a [i32]) -> ListedRows<'a> {
        // A step decoded from bytes can list its rows in any order.
        let rows = if rows.is_sorted() {
            Cow::Borrowed(rows)
        } else {
            let mut sorted = rows.to_vec();
            sorted.sort_unstable();
            Cow::Owned(sorted)
        };
        ListedRows { rows, at: 0 }
    }

    /// Whether `row` is listed, `row` being no less than any asked about before.
    pub(crate) fn contains(&mut self, row: i32) -> bool {
        while self.rows.get(self.at).is_some_and(|listed| *listed < row) {
            self.at += 1;
        }
        self.rows.get(self.at) == Some(&row)
    }
}

fn is_area(first_row: i32, first_column: i32, last_row: i32, last_column: i32) -> bool {
    is_valid_row(first_row)
        && is_valid_row(last_row)
        && is_valid_column_number(first_column)
        && is_valid_column_number(last_column)
        && first_row <= last_row
        && first_column <= last_column
}

impl SortState {
    /// Whether the sorted range and every condition's range are inside the sheet.
    pub fn is_valid(&self) -> bool {
        is_area(
            self.first_row,
            self.first_column,
            self.last_row,
            self.last_column,
        ) && self.conditions.iter().all(|condition| {
            is_area(
                condition.first_row,
                condition.first_column,
                condition.last_row,
                condition.last_column,
            )
        })
    }

    // A sort that names a deleted line no longer sorts what it did, so it goes whole.
    fn with_rows_moved(&self, moved: LineMove) -> Option<SortState> {
        let (first_row, last_row) = moved.span(self.first_row, self.last_row, LAST_ROW)?;
        let conditions = self
            .conditions
            .iter()
            .map(|condition| {
                let (first_row, last_row) =
                    moved.span(condition.first_row, condition.last_row, LAST_ROW)?;
                Some(SortCondition {
                    first_row,
                    last_row,
                    ..condition.clone()
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(SortState {
            first_row,
            last_row,
            conditions,
            ..self.clone()
        })
    }

    fn with_columns_moved(&self, moved: LineMove) -> Option<SortState> {
        let (first_column, last_column) =
            moved.span(self.first_column, self.last_column, LAST_COLUMN)?;
        let conditions = self
            .conditions
            .iter()
            .map(|condition| {
                let (first_column, last_column) =
                    moved.span(condition.first_column, condition.last_column, LAST_COLUMN)?;
                Some(SortCondition {
                    first_column,
                    last_column,
                    ..condition.clone()
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(SortState {
            first_column,
            last_column,
            conditions,
            ..self.clone()
        })
    }
}

impl Worksheet {
    /// Counts every hidden data row of an AutoFilter that has criteria as hidden by it, as
    /// a file stores them; with no criteria the filter hides nothing.
    pub fn mark_filtered_rows(&mut self) {
        // An importer calls this with the entries as the file lists them.
        self.sort_row_entries();
        let Some(filter) = &self.auto_filter else {
            return;
        };
        let filtered_rows = if filter.has_criteria() {
            let data_rows = filter.data_rows();
            let mut rows = self.hidden_rows();
            rows.retain(|row| data_rows.contains(row));
            rows
        } else {
            Vec::new()
        };
        let has_kept_rules = filter.has_kept_rules();
        if let Some(filter) = &mut self.auto_filter {
            // A kept rule may have hidden any of them; a caller that can read the cells
            // narrows them to those no other criterion hides.
            if has_kept_rules {
                filter.kept_rows.clone_from(&filtered_rows);
            }
            filter.filtered_rows = filtered_rows;
        }
    }

    /// The hidden rows in order, as `is_row_hidden` reads them: the first entry of a row
    /// counts.
    pub fn hidden_rows(&self) -> Vec<i32> {
        let mut previous = None;
        self.rows
            .iter()
            .filter(|entry| previous.replace(entry.r) != Some(entry.r) && entry.hidden)
            .map(|entry| entry.r)
            .collect()
    }

    /// Gives each of `rows`, which have no entry, the entry hiding a row would give it.
    pub(crate) fn add_default_rows(&mut self, rows: &[i32]) {
        self.insert_row_entries(
            rows.iter()
                .map(|r| Row {
                    height: constants::DEFAULT_ROW_HEIGHT / constants::ROW_HEIGHT_FACTOR,
                    has_height: false,
                    r: *r,
                    custom_format: false,
                    custom_height: false,
                    s: 0,
                    hidden: false,
                })
                .collect(),
        );
    }

    pub(crate) fn remove_row_entries(&mut self, rows: &[i32]) {
        let mut removed = ListedRows::of(rows);
        self.rows.retain(|row| !removed.contains(row.r));
        // Showing the rows of a large filter would leave the room their entries took.
        if self.rows.len() < self.rows.capacity() / 2 {
            self.rows.shrink_to_fit();
        }
    }

    /// Flips the hidden flag of every entry of `rows`, in time proportional to the rows of
    /// the sheet and those listed.
    pub(crate) fn flip_rows_hidden(&mut self, rows: &[i32]) {
        let mut flipped = ListedRows::of(rows);
        for row in &mut self.rows {
            if flipped.contains(row.r) {
                row.hidden = !row.hidden;
            }
        }
    }
}
