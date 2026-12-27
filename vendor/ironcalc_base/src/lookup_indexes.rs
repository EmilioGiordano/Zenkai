use std::collections::HashMap;
use std::mem::size_of;

use crate::{
    calc_result::CalcResult,
    dependency_index::CellKey,
    expressions::types::CellReferenceIndex,
    functions::util::{has_wildcards, LookupKey},
    model::Model,
    types::Cell,
};

// Bounds what the indexes of one evaluation hold. An entry costs `ENTRY_BYTES` plus its
// text, so a 200k-row column of distinct 8-character codes costs about 13 MB and this
// fits about five of them; past it the functions search cell by cell as without indexes.
const INDEX_BYTES: usize = 64 << 20;
// A hash map slot holds the key, the span and a control byte, and the map grows once it
// is 7/8 full, so a slot is at worst this much per entry.
const ENTRY_BYTES: usize = (size_of::<LookupKey>() + size_of::<Span>() + 1) * 8 / 7;
// What remembering a vector without an index costs.
const VECTOR_BYTES: usize = (size_of::<Vector>() + size_of::<Kept>() + 1) * 8 / 7;

/// A single row or column of cells searched by a lookup function.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Vector {
    sheet: u32,
    row: i32,
    column: i32,
    length: i32,
    along: Along,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Along {
    Rows,
    Columns,
}

/// A whole row or column of a sheet.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Line {
    sheet: u32,
    along: Along,
    number: i32,
}

impl Vector {
    /// `length` cells down from `start`.
    pub(crate) fn down(start: CellReferenceIndex, length: i32) -> Vector {
        Vector::new(start, length, Along::Rows)
    }

    /// `length` cells right from `start`.
    pub(crate) fn across(start: CellReferenceIndex, length: i32) -> Vector {
        Vector::new(start, length, Along::Columns)
    }

    /// The vector covering a range one row high or one column wide.
    pub(crate) fn from_range(
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    ) -> Option<Vector> {
        if left.sheet != right.sheet {
            None
        } else if left.row == right.row {
            Some(Vector::across(left, right.column - left.column + 1))
        } else if left.column == right.column {
            Some(Vector::down(left, right.row - left.row + 1))
        } else {
            None
        }
    }

    fn new(start: CellReferenceIndex, length: i32, along: Along) -> Vector {
        Vector {
            sheet: start.sheet,
            row: start.row,
            column: start.column,
            length,
            along,
        }
    }

    pub(crate) fn sheet(&self) -> u32 {
        self.sheet
    }

    pub(crate) fn length(&self) -> i32 {
        self.length
    }

    pub(crate) fn at(&self, offset: i32) -> CellReferenceIndex {
        let (row, column) = match self.along {
            Along::Rows => (self.row + offset, self.column),
            Along::Columns => (self.row, self.column + offset),
        };
        CellReferenceIndex {
            sheet: self.sheet,
            row,
            column,
        }
    }

    /// How far from its start a cell is, `None` for one that is not in it.
    pub(crate) fn offset_of(&self, (sheet, row, column): CellKey) -> Option<i32> {
        let (is_in_line, offset) = match self.along {
            Along::Rows => (column == self.column, row - self.row),
            Along::Columns => (row == self.row, column - self.column),
        };
        let is_inside = sheet == self.sheet && is_in_line && (0..self.length).contains(&offset);
        is_inside.then_some(offset)
    }

    /// Its first and last cells as (row, column).
    pub(crate) fn corners(&self) -> ((i32, i32), (i32, i32)) {
        let last = self.at(self.length - 1);
        ((self.row, self.column), (last.row, last.column))
    }

    /// How many of its cells are not below `last_row`.
    pub(crate) fn length_to_row(&self, last_row: i32) -> i32 {
        match self.along {
            Along::Rows => (last_row - self.row + 1).clamp(0, self.length.max(0)),
            Along::Columns => self.length,
        }
    }

    /// The row or column it is part of, with the first and last places it takes there.
    pub(crate) fn place(&self) -> (Line, i32, i32) {
        let (number, first) = match self.along {
            Along::Rows => (self.column, self.row),
            Along::Columns => (self.row, self.column),
        };
        let line = Line {
            sheet: self.sheet,
            along: self.along,
            number,
        };
        (line, first, first + self.length - 1)
    }

    /// The cells from the place `first` to the place `last` of the line it is part of.
    pub(crate) fn between(&self, first: i32, last: i32) -> Vector {
        let (_, start, _) = self.place();
        Vector::new(self.at(first - start), last - first + 1, self.along)
    }
}

/// Whether `*`, `?` and `~` in a lookup text are wildcards, as in VLOOKUP, HLOOKUP and
/// MATCH, or plain characters, as in XLOOKUP's exact match. Otherwise every function
/// compares as `exact_matcher` does.
#[derive(Clone, Copy)]
pub(crate) enum Wildcards {
    Apply,
    Literal,
}

/// Which match a lookup function returns when several values are equal.
#[derive(Clone, Copy)]
pub(crate) enum SearchFrom {
    First,
    Last,
}

// The first and last 0-based positions holding a value.
#[derive(Clone, Copy)]
struct Span {
    first: usize,
    last: usize,
}

impl Span {
    fn pick(self, from: SearchFrom) -> usize {
        match from {
            SearchFrom::First => self.first,
            SearchFrom::Last => self.last,
        }
    }
}

enum Kept {
    // Searched once; a second search builds the index, so a vector searched only once, like
    // the growing `$A$1:A1` of a running count, costs no more than before.
    Seen,
    // Holds a formula, or did not fit the budget.
    Unindexed,
    Indexed(HashMap<LookupKey, Span>),
}

/// Indexes of the vectors that lookup functions search for an exact match, built from cells
/// that hold no formula, so they hold for the whole evaluation.
///
/// They live only while an evaluation runs: nothing that changes cells runs then, except a
/// spill, which calls `forget`.
pub(crate) struct LookupIndexes {
    active: bool,
    enabled: bool,
    kept: HashMap<Vector, Kept>,
    budget: usize,
    bytes_left: usize,
}

impl LookupIndexes {
    pub(crate) fn new() -> LookupIndexes {
        LookupIndexes::with_budget(INDEX_BYTES)
    }

    // A separate constructor so tests can exhaust a small budget.
    fn with_budget(budget: usize) -> LookupIndexes {
        LookupIndexes {
            active: false,
            enabled: true,
            kept: HashMap::new(),
            budget,
            bytes_left: budget,
        }
    }

    pub(crate) fn start(&mut self) {
        self.forget();
        self.active = self.enabled;
    }

    pub(crate) fn finish(&mut self) {
        self.forget();
        self.active = false;
    }

    // A spill writes or clears cells an index may cover.
    pub(crate) fn forget(&mut self) {
        self.kept = HashMap::new();
        self.bytes_left = self.budget;
    }

    #[cfg(test)]
    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn spend(&mut self, bytes: usize) -> bool {
        if self.bytes_left >= bytes {
            self.bytes_left -= bytes;
            true
        } else {
            false
        }
    }
}

impl Model<'_> {
    /// The position of the first or last value of `vector` equal to `value`, `Some(None)`
    /// when there is none, or `None` when no index can answer and the caller must search
    /// cell by cell.
    pub(crate) fn indexed_position(
        &mut self,
        vector: Vector,
        wildcards: Wildcards,
        value: &CalcResult,
        from: SearchFrom,
    ) -> Option<Option<usize>> {
        if !self.lookup_indexes.active || vector.length < 1 {
            return None;
        }
        if let (Wildcards::Apply, CalcResult::String(text)) = (wildcards, value) {
            if has_wildcards(text) {
                return None;
            }
        }
        // A blank lookup value, which only XLOOKUP matches, finds blank cells the index lacks.
        let key = LookupKey::of(value)?;
        let indexes = &mut self.lookup_indexes;
        match indexes.kept.get(&vector) {
            Some(Kept::Indexed(spans)) => {
                return Some(spans.get(&key).map(|span| span.pick(from)));
            }
            Some(Kept::Unindexed) => return None,
            Some(Kept::Seen) => {}
            None => {
                if indexes.spend(VECTOR_BYTES) {
                    indexes.kept.insert(vector, Kept::Seen);
                }
                return None;
            }
        }
        let built = self.build_lookup_index(vector);
        let indexes = &mut self.lookup_indexes;
        match built {
            Some(spans) => {
                let position = spans.get(&key).map(|span| span.pick(from));
                indexes.kept.insert(vector, Kept::Indexed(spans));
                Some(position)
            }
            None => {
                indexes.kept.insert(vector, Kept::Unindexed);
                None
            }
        }
    }

    // None when a cell holds a formula, whose value may still change during the evaluation,
    // or when the index does not fit the budget.
    fn build_lookup_index(&mut self, vector: Vector) -> Option<HashMap<LookupKey, Span>> {
        let worksheet = self.workbook.worksheets.get(vector.sheet as usize)?;
        let store = &worksheet.sheet_data;
        let cells: Vec<(usize, &Cell)> = match vector.along {
            Along::Rows if vector.length as usize <= store.row_count() => (0..vector.length)
                .filter_map(|offset| {
                    let cell = store.get(vector.row + offset, vector.column)?;
                    Some((offset as usize, cell))
                })
                .collect(),
            Along::Rows => store
                .rows_sorted()
                .into_iter()
                .filter(|row| (vector.row..vector.row + vector.length).contains(row))
                .filter_map(|row| {
                    let cell = store.get(row, vector.column)?;
                    Some(((row - vector.row) as usize, cell))
                })
                .collect(),
            Along::Columns => store
                .row_cells(vector.row)
                .filter(|(column, _)| {
                    (vector.column..vector.column + vector.length).contains(column)
                })
                .map(|(column, cell)| ((column - vector.column) as usize, cell))
                .collect(),
        };
        let mut spans: HashMap<LookupKey, Span> = HashMap::new();
        let mut bytes = 0;
        for (position, cell) in cells {
            let key = match cell {
                Cell::BooleanCell { v, .. } => LookupKey::Boolean(*v),
                Cell::NumberCell { v, .. } => match LookupKey::number(*v) {
                    Some(key) => key,
                    None => continue,
                },
                Cell::SharedString { si, .. } => {
                    match self.workbook.shared_strings.get(*si as usize) {
                        Some(text) => LookupKey::text(text),
                        // Reads as an error, which equals no lookup value an index answers.
                        None => continue,
                    }
                }
                // A blank or an error equals no lookup value an index answers.
                Cell::EmptyCell { .. } | Cell::ErrorCell { .. } => continue,
                Cell::CellFormula { .. } | Cell::ArrayFormula(_) | Cell::SpillCell(_) => {
                    return None
                }
            };
            if let Some(span) = spans.get_mut(&key) {
                span.last = position;
                continue;
            }
            bytes += ENTRY_BYTES
                + match &key {
                    LookupKey::Text(text) => text.len(),
                    _ => 0,
                };
            if bytes > self.lookup_indexes.bytes_left {
                return None;
            }
            spans.insert(
                key,
                Span {
                    first: position,
                    last: position,
                },
            );
        }
        if !self.lookup_indexes.spend(bytes) {
            return None;
        }
        Some(spans)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{LookupIndexes, SearchFrom, Vector, Wildcards, ENTRY_BYTES, VECTOR_BYTES};
    use crate::calc_result::CalcResult;
    use crate::expressions::types::CellReferenceIndex;
    use crate::test::util::new_empty_model;
    use crate::Model;

    const ROWS: i32 = 100;

    fn column_a() -> Vector {
        let start = CellReferenceIndex {
            sheet: 0,
            row: 1,
            column: 1,
        };
        Vector::down(start, ROWS)
    }

    // A1:A100 holds 2 to 101; the indexes are started with `budget` bytes.
    fn numbers(budget: usize) -> Model<'static> {
        let mut model = new_empty_model();
        for row in 1..=ROWS {
            model._set(&format!("A{row}"), &(row + 1).to_string());
        }
        model.evaluate();
        model.lookup_indexes = LookupIndexes::with_budget(budget);
        model.lookup_indexes.start();
        model
    }

    fn find(model: &mut Model, number: f64) -> Option<Option<usize>> {
        let value = CalcResult::Number(number);
        model.indexed_position(column_a(), Wildcards::Apply, &value, SearchFrom::First)
    }

    #[test]
    fn a_vector_is_indexed_when_searched_a_second_time() {
        let mut model = numbers(super::INDEX_BYTES);
        assert_eq!(find(&mut model, 50.0), None);
        assert_eq!(find(&mut model, 50.0), Some(Some(48)));
        assert_eq!(find(&mut model, 7.0), Some(Some(5)));
        assert_eq!(find(&mut model, 500.0), Some(None));
        model.lookup_indexes.finish();
        assert_eq!(find(&mut model, 50.0), None);
    }

    #[test]
    fn an_index_is_kept_only_within_the_budget() {
        let needed = VECTOR_BYTES + ROWS as usize * ENTRY_BYTES;
        let mut model = numbers(needed);
        find(&mut model, 50.0);
        assert_eq!(find(&mut model, 50.0), Some(Some(48)));
        let mut model = numbers(needed - 1);
        find(&mut model, 50.0);
        assert_eq!(find(&mut model, 50.0), None);
        assert_eq!(find(&mut model, 50.0), None);
    }

    #[test]
    fn every_finite_number_is_answered_by_the_index() {
        let mut model = numbers(super::INDEX_BYTES);
        find(&mut model, 50.0);
        assert_eq!(find(&mut model, 1.5), Some(None));
        assert_eq!(find(&mut model, 0.0), Some(None));
        assert_eq!(find(&mut model, 1E-300), Some(None));
        assert_eq!(find(&mut model, 7.0), Some(Some(5)));
        assert_eq!(find(&mut model, 7.000000000000001), Some(None));
        assert_eq!(find(&mut model, f64::INFINITY), None);
    }

    #[test]
    fn vlookup_match_and_xlookup_share_one_index() {
        let mut model = numbers(super::INDEX_BYTES);
        let value = CalcResult::Number(9.0);
        let wildcards = [Wildcards::Apply, Wildcards::Literal, Wildcards::Apply];
        let found = wildcards.map(|wildcards| {
            model.indexed_position(column_a(), wildcards, &value, SearchFrom::First)
        });
        assert_eq!(found, [None, Some(Some(7)), Some(Some(7))]);
    }
}
