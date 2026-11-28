//! Row and column entries changed many at a time, in one pass over the sheet's entries.
//! The per-line setters scan the entries for every line, which is quadratic over a
//! selection of many lines.
//!
//! IronCalc reads the first entry that names a row or a column, and a file can hold
//! several. These edits change that first entry and keep the others as they are, and the
//! entries they do not touch keep their order, so undoing an edit gives the sheet back
//! exactly.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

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

// The first entry of each row, and the entries after it that name the same row.
struct RowIndex<'a> {
    first: HashMap<i32, &'a Row>,
    later: HashMap<i32, Vec<&'a Row>>,
}

impl<'a> RowIndex<'a> {
    fn of(rows: &'a [Row]) -> RowIndex<'a> {
        let mut first = HashMap::new();
        let mut later: HashMap<i32, Vec<&Row>> = HashMap::new();
        for row in rows {
            match first.entry(row.r) {
                Entry::Vacant(slot) => {
                    slot.insert(row);
                }
                Entry::Occupied(_) => later.entry(row.r).or_default().push(row),
            }
        }
        RowIndex { first, later }
    }

    // The change that gives `row` the entry `new` as its first, if that is a change.
    fn change(&self, row: i32, new: Option<Row>) -> Option<RowChange> {
        let old = self.first.get(&row).map(|entry| (*entry).clone());
        (old != new).then(|| RowChange {
            row,
            old,
            new,
            duplicates: self
                .later
                .get(&row)
                .map(|entries| entries.iter().map(|entry| (*entry).clone()).collect())
                .unwrap_or_default(),
        })
    }
}

impl Worksheet {
    /// The changes that give each listed row its height (in the unit of
    /// [crate::Model::set_row_height]) and mark it as set by hand.
    pub(crate) fn plan_row_heights(&self, heights: &[(i32, f64)]) -> Vec<RowChange> {
        let wanted: HashMap<i32, f64> = heights
            .iter()
            .copied()
            .filter(|(row, _)| (1..=LAST_ROW).contains(row))
            .collect();
        let index = RowIndex::of(&self.rows);
        let mut changes: Vec<RowChange> = wanted
            .into_iter()
            .filter_map(|(row, height)| {
                let mut new = index
                    .first
                    .get(&row)
                    .map(|entry| (*entry).clone())
                    .unwrap_or(Row {
                        r: row,
                        height: 0.0,
                        custom_format: false,
                        custom_height: true,
                        s: 0,
                        hidden: false,
                    });
                new.height = height / constants::ROW_HEIGHT_FACTOR;
                new.custom_height = true;
                index.change(row, Some(new))
            })
            .collect();
        changes.sort_by_key(|change| change.row);
        changes
    }

    /// The changes that hide or show the rows `first` to `last`. Showing touches only the
    /// rows that have an entry; hiding gives the others one.
    pub(crate) fn plan_rows_hidden(&self, first: i32, last: i32, hidden: bool) -> Vec<RowChange> {
        let (first, last) = (first.max(1), last.min(LAST_ROW));
        let index = RowIndex::of(&self.rows);
        let mut changes: Vec<RowChange> = index
            .first
            .iter()
            .filter(|(row, entry)| (first..=last).contains(row) && entry.hidden != hidden)
            .filter_map(|(row, entry)| {
                index.change(
                    *row,
                    Some(Row {
                        hidden,
                        ..(*entry).clone()
                    }),
                )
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

    /// Sets each changed row to its new entry, or to its old one when `undo`. The entries
    /// of the other rows stay where they are; a row's entry takes the place of its first.
    pub(crate) fn apply_row_changes(&mut self, changes: &[RowChange], undo: bool) {
        let affected: HashMap<i32, &RowChange> =
            changes.iter().map(|change| (change.row, change)).collect();
        let target = |change: &RowChange| {
            let first = if undo { &change.old } else { &change.new };
            first
                .iter()
                .chain(change.duplicates.iter())
                .cloned()
                .collect::<Vec<Row>>()
        };
        let mut rows = Vec::with_capacity(self.rows.len() + changes.len());
        let mut placed: HashSet<i32> = HashSet::new();
        for entry in self.rows.drain(..) {
            match affected.get(&entry.r) {
                None => rows.push(entry),
                Some(change) => {
                    if placed.insert(entry.r) {
                        rows.extend(target(change));
                    }
                }
            }
        }
        let mut fresh: Vec<&RowChange> = changes
            .iter()
            .filter(|change| !placed.contains(&change.row))
            .collect();
        fresh.sort_by_key(|change| change.row);
        if rows.windows(2).all(|pair| pair[0].r <= pair[1].r) {
            let mut merged = Vec::with_capacity(rows.len() + fresh.len());
            let mut pending = fresh.into_iter().peekable();
            for row in rows {
                while let Some(change) = pending.next_if(|change| change.row < row.r) {
                    merged.extend(target(change));
                }
                merged.push(row);
            }
            for change in pending {
                merged.extend(target(change));
            }
            self.rows = merged;
        } else {
            for change in fresh {
                rows.extend(target(change));
            }
            self.rows = rows;
        }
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
    /// `None` when nothing changes.
    pub(crate) fn plan_column_widths(&self, runs: &[(i32, i32, f64)]) -> Option<Vec<Col>> {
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
                        col.custom_width = true;
                    }
                    slot => {
                        *slot = Some(Col {
                            min: at,
                            max: at,
                            width,
                            custom_width: true,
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
    /// or shown, as [Worksheet::set_column_hidden] does for each: hiding keeps the width
    /// (the default one for a column that has none of its own), and showing drops the entry
    /// of a column that has nothing left to say. `None` when nothing changes.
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
                if !col.custom_width {
                    col.width = constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR;
                }
                col.hidden = true;
                col.custom_width =
                    col.width * constants::COLUMN_WIDTH_FACTOR != constants::DEFAULT_COLUMN_WIDTH;
                Some(col)
            } else {
                col.and_then(|mut col| {
                    col.hidden = false;
                    if !col.custom_width {
                        col.width =
                            constants::DEFAULT_COLUMN_WIDTH / constants::COLUMN_WIDTH_FACTOR;
                    }
                    (col.style.is_some() || !col.has_default_width()).then_some(col)
                })
            };
        }
        self.cols_with_slots(first, last, &slots)
    }
}
