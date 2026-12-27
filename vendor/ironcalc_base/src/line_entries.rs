//! Row and column entries changed many at a time, in one pass over the sheet's entries.
//! The per-line setters scan the entries for every line, which is quadratic over a
//! selection of many lines.
//!
//! IronCalc reads the first entry that names a row or a column, and a file can hold
//! several. These edits change that first entry and keep the others as they are, and the
//! entries they do not touch keep their order, so undoing an edit gives the sheet back
//! exactly.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use crate::auto_filter::ListedRows;
use crate::constants::{self, LAST_COLUMN, LAST_ROW};
use crate::types::{Col, Row, Worksheet};
use crate::user_model::history::RowChange;

fn same_column_properties(a: &Col, b: &Col) -> bool {
    a.width == b.width
        && a.custom_width == b.custom_width
        && a.hidden == b.hidden
        && a.style == b.style
}

// Joins neighbouring columns that have the same properties into ranges.
fn compress(slots: &[Option<Col>], first: i32) -> Vec<Col> {
    let mut cols: Vec<Col> = Vec::new();
    for (offset, slot) in slots.iter().enumerate() {
        let Some(col) = slot else { continue };
        let at = first + offset as i32;
        match cols.last_mut() {
            Some(last) if last.max + 1 == at && same_column_properties(last, col) => last.max = at,
            _ => cols.push(Col {
                min: at,
                max: at,
                width: col.width,
                custom_width: col.custom_width,
                hidden: col.hidden,
                style: col.style,
            }),
        }
    }
    cols
}

// The first entry of each row: the one IronCalc reads and the only one an edit changes.
struct RowIndex<'a> {
    first: HashMap<i32, &'a Row>,
    repeated: HashSet<i32>,
}

impl<'a> RowIndex<'a> {
    fn of(rows: &'a [Row]) -> RowIndex<'a> {
        let mut first = HashMap::new();
        let mut repeated = HashSet::new();
        for row in rows {
            if first.contains_key(&row.r) {
                repeated.insert(row.r);
            } else {
                first.insert(row.r, row);
            }
        }
        RowIndex { first, repeated }
    }

    // The change that gives `row` the entry `new` as its first, if that is a change.
    fn change(&self, row: i32, new: Option<Row>) -> Option<RowChange> {
        let old = self.first.get(&row).map(|entry| (*entry).clone());
        (old != new).then_some(RowChange { row, old, new })
    }
}

impl Worksheet {
    /// The changes that give each listed row its height (in the unit of
    /// [crate::Model::set_row_height]). A height set `by_hand` marks the row so; otherwise the
    /// height is the content's, and rows set by hand or hidden keep theirs.
    pub(crate) fn plan_row_heights(&self, heights: &[(i32, f64)], by_hand: bool) -> Vec<RowChange> {
        let wanted: HashMap<i32, f64> = heights
            .iter()
            .copied()
            .filter(|(row, _)| (1..=LAST_ROW).contains(row))
            .collect();
        let index = RowIndex::of(&self.rows);
        let mut changes: Vec<RowChange> = wanted
            .into_iter()
            .filter(|(row, _)| {
                by_hand
                    || index
                        .first
                        .get(row)
                        .is_none_or(|entry| !entry.custom_height && !entry.hidden)
            })
            .filter_map(|(row, height)| {
                let mut new = index
                    .first
                    .get(&row)
                    .map(|entry| (*entry).clone())
                    .unwrap_or(Row {
                        r: row,
                        height: 0.0,
                        has_height: true,
                        custom_format: false,
                        custom_height: by_hand,
                        s: 0,
                        hidden: false,
                    });
                new.height = height / constants::ROW_HEIGHT_FACTOR;
                new.has_height = true;
                new.custom_height = by_hand;
                index.change(row, Some(new))
            })
            .collect();
        changes.sort_by_key(|change| change.row);
        changes
    }

    /// The changes that hide or show the rows `first` to `last`. Showing touches only the
    /// rows that have an entry, and takes back one that hiding made; hiding gives the others
    /// one.
    pub(crate) fn plan_rows_hidden(&self, first: i32, last: i32, hidden: bool) -> Vec<RowChange> {
        let (first, last) = (first.max(1), last.min(LAST_ROW));
        let index = RowIndex::of(&self.rows);
        let mut changes: Vec<RowChange> = index
            .first
            .iter()
            .filter(|(row, entry)| (first..=last).contains(row) && entry.hidden != hidden)
            .filter_map(|(row, entry)| {
                let shown = Row {
                    hidden,
                    ..(*entry).clone()
                };
                // The first entry of a repeated row going would put the next in force.
                let bare = !hidden && shown.is_bare() && !index.repeated.contains(row);
                index.change(*row, (!bare).then_some(shown))
            })
            .collect();
        if hidden {
            changes.extend(
                (first..=last)
                    .filter(|row| !index.first.contains_key(row))
                    .filter_map(|row| {
                        index.change(
                            row,
                            Some(Row {
                                r: row,
                                height: constants::DEFAULT_ROW_HEIGHT
                                    / constants::ROW_HEIGHT_FACTOR,
                                has_height: false,
                                custom_format: false,
                                custom_height: false,
                                s: 0,
                                hidden: true,
                            }),
                        )
                    }),
            );
        }
        changes.sort_by_key(|change| change.row);
        changes
    }

    /// Takes back the entries of `rows`, which were just shown, that say nothing any more,
    /// and lists them, as they stood, in row order. A row whose entry a file repeats keeps it.
    pub(crate) fn drop_bare_rows(&mut self, rows: &[i32]) -> Vec<Row> {
        let mut wanted = ListedRows::of(rows);
        let mut dropped = Vec::with_capacity(rows.len().min(self.rows.len()));
        for (at, entry) in self.rows.iter().enumerate() {
            let names_it = |other: Option<&Row>| other.is_some_and(|other| other.r == entry.r);
            let repeated = names_it(self.rows.get(at + 1))
                || at
                    .checked_sub(1)
                    .is_some_and(|before| names_it(self.rows.get(before)));
            if wanted.contains(entry.r) && entry.is_bare() && !repeated {
                dropped.push(entry.clone());
            }
        }
        dropped.shrink_to_fit();
        let removed: Vec<i32> = dropped.iter().map(|entry| entry.r).collect();
        self.remove_row_entries(&removed);
        dropped
    }

    /// Sets each changed row to its new entry, or to its old one when `undo`. A row that
    /// has an entry changes it where it stands, so no entry moves; one that has none gets
    /// it (or loses it) in row order.
    pub(crate) fn apply_row_changes(&mut self, changes: &[RowChange], undo: bool) {
        let mut removed: HashSet<usize> = HashSet::new();
        let mut fresh: Vec<Row> = Vec::new();
        for change in changes {
            let (from, to) = if undo {
                (&change.new, &change.old)
            } else {
                (&change.old, &change.new)
            };
            let at = from
                .as_ref()
                .and_then(|_| self.row_entry_position(change.row));
            match (at, to) {
                (Some(at), Some(row)) if row.r == change.row => self.rows[at] = row.clone(),
                // A step decoded from bytes can give a row an entry naming another; it
                // goes where that row's entries are, so the order holds.
                (Some(at), Some(row)) => {
                    removed.insert(at);
                    fresh.push(row.clone());
                }
                (Some(at), None) => {
                    removed.insert(at);
                }
                (None, Some(row)) => fresh.push(row.clone()),
                (None, None) => {}
            }
        }
        if !removed.is_empty() {
            let mut at = 0;
            self.rows.retain(|_| {
                at += 1;
                !removed.contains(&(at - 1))
            });
        }
        self.insert_row_entries(fresh);
    }

    // The first entry that names each of the columns `first` to `last`, as one column each.
    fn column_slots(&self, first: i32, last: i32) -> Vec<Option<Col>> {
        let len = (last - first + 1) as usize;
        let mut slots: Vec<Option<Col>> = vec![None; len];
        // `next[i]` leads to the first column from `i` on that no entry has named yet.
        let mut next: Vec<usize> = (0..=len).collect();
        fn find(next: &mut [usize], mut at: usize) -> usize {
            while next[at] != at {
                next[at] = next[next[at]];
                at = next[at];
            }
            at
        }
        for col in &self.cols {
            let (from, to) = (col.min.max(first), col.max.min(last));
            if from > to {
                continue;
            }
            let mut at = find(&mut next, (from - first) as usize);
            while at < len && first + at as i32 <= to {
                slots[at] = Some(Col {
                    min: first + at as i32,
                    max: first + at as i32,
                    width: col.width,
                    custom_width: col.custom_width,
                    hidden: col.hidden,
                    style: col.style,
                });
                next[at] = at + 1;
                at = find(&mut next, at + 1);
            }
        }
        slots
    }

    pub(crate) fn column_entry(&self, column: i32) -> Option<Col> {
        self.column_slots(column, column).pop().flatten()
    }

    /// The entries of the sheet's columns once the inserted `columns` have `entry`, at the
    /// width `by_default` when it is one of the default width. `None` when nothing changes, as
    /// for columns inserted inside a run that already gives them the same.
    pub(crate) fn plan_inserted_columns(
        &self,
        columns: RangeInclusive<i32>,
        entry: Option<Col>,
        by_default: f64,
    ) -> Option<Vec<Col>> {
        let (first, last) = columns.into_inner();
        let slots = self.column_slots(first, last);
        let is_given = |slot: &Option<Col>| match (slot, &entry) {
            (Some(slot), Some(entry)) => same_column_properties(slot, entry),
            (Some(slot), None) => {
                !slot.hidden && slot.style.unwrap_or(0) == 0 && slot.has_default_width()
            }
            (None, None) => true,
            (None, Some(_)) => false,
        };
        if slots.iter().all(is_given) {
            return None;
        }
        let entry = entry.map(|mut entry| {
            if entry.has_default_width() {
                entry.width = by_default;
            }
            entry
        });
        self.cols_with_slots(first, last, &vec![entry; slots.len()])
    }

    // `self.cols` with the columns `first` to `last` given as `slots`. An entry that
    // reaches outside is cut at the edge, and the entries outside keep their order.
    // `None` when that changes nothing.
    fn cols_with_slots(&self, first: i32, last: i32, slots: &[Option<Col>]) -> Option<Vec<Col>> {
        let pieces = compress(slots, first);
        let mut cols = Vec::with_capacity(self.cols.len() + pieces.len() + 2);
        let mut placed = false;
        for col in &self.cols {
            if col.max < first || col.min > last {
                if !placed && col.min > last {
                    cols.extend(pieces.iter().cloned());
                    placed = true;
                }
                cols.push(col.clone());
                continue;
            }
            if col.min < first {
                cols.push(Col {
                    max: first - 1,
                    ..col.clone()
                });
            }
            if !placed {
                cols.extend(pieces.iter().cloned());
                placed = true;
            }
            if col.max > last {
                cols.push(Col {
                    min: last + 1,
                    ..col.clone()
                });
            }
        }
        if !placed {
            cols.extend(pieces);
        }
        (cols != self.cols).then_some(cols)
    }

    /// The entries of the sheet's columns after each column of the runs
    /// `(first, last, width)` takes its width (in the unit of
    /// [crate::Model::set_column_width]), keeping its style and whether it is hidden.
    /// `custom` marks the widths as set by hand. `None` when nothing changes.
    pub(crate) fn plan_column_widths(
        &self,
        runs: &[(i32, i32, f64)],
        custom: bool,
    ) -> Option<Vec<Col>> {
        let runs: Vec<(i32, i32, f64)> = runs
            .iter()
            .map(|(first, last, width)| ((*first).max(1), (*last).min(LAST_COLUMN), *width))
            .filter(|(first, last, _)| first <= last)
            .collect();
        let first = runs.iter().map(|(first, _, _)| *first).min()?;
        let last = runs.iter().map(|(_, last, _)| *last).max()?;
        let mut slots = self.column_slots(first, last);
        for (run_first, run_last, width) in &runs {
            let width = width / constants::COLUMN_WIDTH_FACTOR;
            for at in *run_first..=*run_last {
                match &mut slots[(at - first) as usize] {
                    Some(col) => {
                        col.width = width;
                        col.custom_width = custom;
                    }
                    slot => {
                        *slot = Some(Col {
                            min: at,
                            max: at,
                            width,
                            custom_width: custom,
                            hidden: false,
                            style: None,
                        })
                    }
                }
            }
        }
        self.cols_with_slots(first, last, &slots)
    }

    /// The entries of the sheet's columns after the columns `first` to `last` are hidden
    /// or shown. A column keeps the width and the custom flag it has, so showing gives back
    /// what hiding took; one with no entry gets one at the default width, and showing drops
    /// the entry of a column that has nothing left to say: no style and the default width,
    /// not set by hand. `None` when nothing changes.
    pub(crate) fn plan_columns_hidden(
        &self,
        first: i32,
        last: i32,
        hidden: bool,
    ) -> Option<Vec<Col>> {
        let (first, last) = (first.max(1), last.min(LAST_COLUMN));
        if first > last {
            return None;
        }
        let mut slots = self.column_slots(first, last);
        for (offset, slot) in slots.iter_mut().enumerate() {
            let at = first + offset as i32;
            let col = slot.take();
            *slot = if hidden {
                let mut col = col.unwrap_or(Col {
                    min: at,
                    max: at,
                    width: constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR,
                    custom_width: false,
                    hidden: true,
                    style: None,
                });
                col.hidden = true;
                Some(col)
            } else {
                col.and_then(|mut col| {
                    col.hidden = false;
                    (col.style.is_some() || !col.has_default_width()).then_some(col)
                })
            };
        }
        self.cols_with_slots(first, last, &slots)
    }

    /// The entries after the `count` columns from `first` move by `delta`.
    pub(crate) fn cols_with_block_moved(&self, first: i32, count: i32, delta: i32) -> Vec<Col> {
        let start = first.min(first + delta);
        let end = (first + count - 1).max(first + count - 1 + delta);
        let mut slots = self.column_slots(start, end);
        // The block and the columns it crosses trade places.
        let crossed = delta.unsigned_abs() as usize;
        if delta > 0 {
            slots.rotate_right(crossed);
        } else {
            slots.rotate_left(crossed);
        }
        self.cols_with_slots(start, end, &slots)
            .unwrap_or_else(|| self.cols.clone())
    }

    // The entry of each of the `count` columns from `first`.
    pub(crate) fn column_entries(&self, first: i32, count: i32) -> Vec<Option<Col>> {
        self.column_slots(first, first + count - 1)
    }

    /// The entries of the sheet's columns once those from `first` on have the size and the style
    /// of `entries`, each staying hidden or shown as it is. `None` when nothing changes.
    pub(crate) fn plan_columns_given(
        &self,
        first: i32,
        entries: &[Option<Col>],
    ) -> Option<Vec<Col>> {
        let last = first + entries.len() as i32 - 1;
        let slots: Vec<Option<Col>> = self
            .column_slots(first, last)
            .iter()
            .zip(entries)
            .map(|(old, new)| {
                let mut entry = new.clone().unwrap_or(Col {
                    min: first,
                    max: first,
                    width: constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR,
                    custom_width: false,
                    hidden: false,
                    style: None,
                });
                entry.hidden = old.as_ref().is_some_and(|old| old.hidden);
                (entry.hidden || entry.style.is_some() || !entry.has_default_width())
                    .then_some(entry)
            })
            .collect();
        self.cols_with_slots(first, last, &slots)
    }

    // The entries of the `count` rows from `first`, each with its place among them.
    pub(crate) fn row_entries_among(&self, first: i32, count: i32) -> Vec<(i32, Row)> {
        RowIndex::of(&self.rows)
            .first
            .into_iter()
            .filter(|(row, _)| (first..first + count).contains(row))
            .map(|(row, entry)| (row - first, entry.clone()))
            .collect()
    }

    // The changes that give the `count` rows from `first` the size and the style of `entries`,
    // and none to a row without one, each row staying hidden or shown as it is.
    pub(crate) fn plan_rows_given(
        &self,
        first: i32,
        count: i32,
        entries: &[(i32, Row)],
    ) -> Vec<RowChange> {
        let index = RowIndex::of(&self.rows);
        let given: HashMap<i32, &Row> = entries.iter().map(|(at, row)| (first + at, row)).collect();
        let mut rows: Vec<i32> = index
            .first
            .keys()
            .filter(|row| (first..first + count).contains(*row))
            .chain(given.keys())
            .copied()
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows.into_iter()
            .filter_map(|row| {
                let mut entry = given.get(&row).map_or_else(
                    || Row {
                        r: row,
                        height: constants::DEFAULT_ROW_HEIGHT / constants::ROW_HEIGHT_FACTOR,
                        has_height: false,
                        custom_format: false,
                        custom_height: false,
                        s: 0,
                        hidden: false,
                    },
                    |given| (*given).clone(),
                );
                entry.r = row;
                entry.hidden = index.first.get(&row).is_some_and(|old| old.hidden);
                // Dropping the first of a row's repeated entries would put the next in force.
                let says_something = !entry.is_bare() || index.repeated.contains(&row);
                index.change(row, says_something.then_some(entry))
            })
            .collect()
    }

    /// Index 0 is column `first`.
    pub fn column_styles(&self, first: i32, last: i32) -> Result<Vec<i32>, String> {
        if first < 1 || last > LAST_COLUMN || first > last {
            return Err(format!("Invalid column range {first}:{last}"));
        }
        Ok(self
            .column_slots(first, last)
            .iter()
            .map(|slot| slot.as_ref().and_then(|col| col.style).unwrap_or(0))
            .collect())
    }

    pub(crate) fn row_styles(&self) -> HashMap<i32, i32> {
        RowIndex::of(&self.rows)
            .first
            .into_iter()
            .filter(|(row, entry)| entry.custom_format && (1..=LAST_ROW).contains(row))
            .map(|(row, entry)| (row, entry.s))
            .collect()
    }

    pub(crate) fn plan_column_styles_cleared(&self, first: i32, last: i32) -> Option<Vec<Col>> {
        let (first, last) = (first.max(1), last.min(LAST_COLUMN));
        if first > last {
            return None;
        }
        let mut slots = self.column_slots(first, last);
        for slot in slots.iter_mut() {
            *slot = slot.take().and_then(|mut col| {
                col.style = None;
                (col.hidden || !col.has_default_width()).then_some(col)
            });
        }
        self.cols_with_slots(first, last, &slots)
    }

    pub(crate) fn plan_column_styles(
        &self,
        first: i32,
        last: i32,
        styles: &[Option<i32>],
    ) -> Option<Vec<Col>> {
        let (first, last) = (first.max(1), last.min(LAST_COLUMN));
        if first > last {
            return None;
        }
        let mut slots = self.column_slots(first, last);
        for (offset, (slot, desired)) in slots.iter_mut().zip(styles).enumerate() {
            let at = first + offset as i32;
            let style = desired.filter(|&s| s != 0);
            let existing = slot.take();
            *slot = match (existing, style) {
                (Some(col), style) if col.style.unwrap_or(0) == style.unwrap_or(0) => Some(col),
                (Some(mut col), style) => {
                    col.style = style;
                    (col.style.is_some() || col.hidden || !col.has_default_width()).then_some(col)
                }
                (None, Some(s)) => Some(Col {
                    min: at,
                    max: at,
                    width: constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR,
                    custom_width: false,
                    hidden: false,
                    style: Some(s),
                }),
                (None, None) => None,
            };
        }
        self.cols_with_slots(first, last, &slots)
    }

    pub(crate) fn plan_row_styles_cleared(&self, rows: &[i32]) -> Vec<RowChange> {
        let index = RowIndex::of(&self.rows);
        let mut rows = rows.to_vec();
        rows.sort_unstable();
        rows.dedup();
        rows.into_iter()
            .filter_map(|row| {
                let entry = index.first.get(&row)?;
                index.change(
                    row,
                    Some(Row {
                        custom_format: false,
                        s: 0,
                        ..(*entry).clone()
                    }),
                )
            })
            .collect()
    }

    // `None` when more than `limit` rows would change.
    pub(crate) fn plan_row_styles(
        &self,
        styles: impl IntoIterator<Item = (i32, Option<i32>)>,
        limit: usize,
    ) -> Option<Vec<RowChange>> {
        let index = RowIndex::of(&self.rows);
        let mut changes: Vec<RowChange> = Vec::new();
        for (row, style) in styles {
            if !(1..=LAST_ROW).contains(&row) {
                continue;
            }
            let existing = index.first.get(&row).map(|entry| (*entry).clone());
            let new = match (existing, style) {
                (Some(mut entry), Some(s)) => {
                    entry.custom_format = true;
                    entry.s = s;
                    Some(entry)
                }
                (None, Some(s)) => Some(Row {
                    r: row,
                    height: constants::DEFAULT_ROW_HEIGHT / constants::ROW_HEIGHT_FACTOR,
                    has_height: false,
                    custom_format: true,
                    custom_height: false,
                    s,
                    hidden: false,
                }),
                (Some(mut entry), None) => {
                    entry.custom_format = false;
                    entry.s = 0;
                    // Dropping the first of a row's repeated entries would put the next in force.
                    (!entry.is_bare() || index.repeated.contains(&row)).then_some(entry)
                }
                (None, None) => None,
            };
            if let Some(change) = index.change(row, new) {
                if changes.len() == limit {
                    return None;
                }
                changes.push(change);
            }
        }
        changes.sort_by_key(|change| change.row);
        Some(changes)
    }
}
