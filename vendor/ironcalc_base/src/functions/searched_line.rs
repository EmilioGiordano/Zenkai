use std::borrow::Cow;

use crate::{
    calc_result::CalcResult,
    final_lines::{kind_at, values_back, values_in},
    lookup_indexes::{SearchFrom, Vector},
    model::Model,
};

use super::{
    binary_search::{find_sorted, Order},
    util::{compare_lookup_values, compare_neighbours, ValueKind, ValueRef},
};

// Past this many cells of other types, the sorted searches of a call read once where those of each
// type are. Looking at one costs a search of its row, so this is far less than that reading.
const MAX_PASSED: usize = if cfg!(test) { 64 } else { 1024 };

/// What a call evaluates between the first of its searches in a row or column and the last.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BetweenSearches {
    Nothing,
    /// The cells of the results or of the values looked up, which may spill over the ones searched.
    Cells,
}

pub(crate) struct SearchedLine {
    source: Source,
    // Kept from the first sorted search that needs them.
    positions: Option<Positions>,
    // How many cells the sorted searches passed over without them.
    passed: usize,
    // Whether a search already went over the cells where they are.
    is_gone_over: bool,
}

enum Source {
    // Cells with their final value, read only as they are compared.
    Cells(Vector),
    // The values, or those before the blank cells that end the line.
    Values {
        read: Vec<CalcResult>,
        length: usize,
    },
}

// Where the values of each type are, in order.
#[derive(Default)]
struct Positions {
    numbers: Vec<usize>,
    texts: Vec<usize>,
    booleans: Vec<usize>,
}

impl Positions {
    fn note(&mut self, index: usize, kind: Option<ValueKind>) {
        match kind {
            Some(ValueKind::Number) => self.numbers.push(index),
            Some(ValueKind::Text) => self.texts.push(index),
            Some(ValueKind::Boolean) => self.booleans.push(index),
            None => {}
        }
    }

    fn next(&self, kind: ValueKind, from: usize, before: usize) -> Option<usize> {
        let same_kind = match kind {
            ValueKind::Number => &self.numbers,
            ValueKind::Text => &self.texts,
            ValueKind::Boolean => &self.booleans,
        };
        let next = same_kind.partition_point(|position| *position < from);
        same_kind.get(next).copied().filter(|found| *found < before)
    }
}

impl SearchedLine {
    pub(crate) fn of_values(read: Vec<CalcResult>) -> SearchedLine {
        let length = read.len();
        SearchedLine::reading(Source::Values { read, length })
    }

    fn reading(source: Source) -> SearchedLine {
        SearchedLine {
            source,
            positions: None,
            passed: 0,
            is_gone_over: false,
        }
    }

    pub(crate) fn length(&self) -> usize {
        match &self.source {
            Source::Cells(vector) => vector.length() as usize,
            Source::Values { length, .. } => *length,
        }
    }

    pub(crate) fn value(&self, model: &Model, index: usize) -> Cow<'_, CalcResult> {
        match &self.source {
            Source::Cells(vector) => Cow::Owned(model.final_value(vector.at(index as i32))),
            Source::Values { read, .. } => match read.get(index) {
                Some(value) => Cow::Borrowed(value),
                None => Cow::Owned(CalcResult::EmptyCell),
            },
        }
    }

    pub(crate) fn find_sorted(
        &mut self,
        model: &mut Model,
        target: &CalcResult,
        order: Order,
    ) -> Option<usize> {
        let zero = CalcResult::Number(0.0);
        let target = match target {
            CalcResult::EmptyCell | CalcResult::EmptyArg => &zero,
            _ => target,
        };
        let kind = ValueRef::from(target).kind()?;
        let end = match (&self.source, &self.positions) {
            (Source::Cells(vector), None) => model.last_of_kind(*vector, kind)? + 1,
            _ => self.length(),
        };
        find_sorted(self.length(), order, |from, before| {
            let probed = self.next_of_kind(model, kind, from, before.min(end))?;
            let compared = compare_lookup_values(&self.value(model, probed), target);
            Some((probed, compared))
        })
    }

    fn next_of_kind(
        &mut self,
        model: &Model,
        kind: ValueKind,
        from: usize,
        before: usize,
    ) -> Option<usize> {
        if let (Source::Cells(vector), None) = (&self.source, &self.positions) {
            let end = before.min(from.saturating_add(MAX_PASSED - self.passed));
            let found =
                (from..end).find(|index| kind_at(&model.workbook, *vector, *index) == Some(kind));
            if found.is_some() || end >= before {
                self.passed += found.unwrap_or(end).saturating_sub(from);
                return found;
            }
        }
        if self.positions.is_none() {
            self.positions = Some(self.read_positions(model));
        }
        self.positions.as_ref()?.next(kind, from, before)
    }

    // Before the searches that compare every cell, or a second one that may: from then on the
    // cost is that of a list, however many values the call looks up.
    fn read_whole(&mut self, model: &Model) {
        if let Source::Cells(vector) = self.source {
            self.source = Source::Values {
                read: model.final_values(vector),
                length: vector.length() as usize,
            };
        }
    }

    fn read_positions(&self, model: &Model) -> Positions {
        let mut positions = Positions::default();
        match &self.source {
            Source::Cells(vector) => {
                for (offset, value) in values_in(&model.workbook, *vector) {
                    positions.note(offset, value.kind());
                }
            }
            Source::Values { read, .. } => {
                for (index, value) in read.iter().enumerate() {
                    positions.note(index, ValueRef::from(value).kind());
                }
            }
        }
        positions
    }

    pub(crate) fn position(
        &mut self,
        model: &Model,
        from: SearchFrom,
        matches: &dyn Fn(ValueRef<'_>) -> bool,
    ) -> Option<usize> {
        if self.is_gone_over {
            self.read_whole(model);
        }
        self.is_gone_over = true;
        let workbook = &model.workbook;
        let (read, length) = match &self.source {
            Source::Cells(vector) => {
                let length = vector.length() as usize;
                return match from {
                    SearchFrom::First => {
                        first_match(values_in(workbook, *vector), |step| step, length, matches)
                    }
                    SearchFrom::Last => {
                        let place = |step: usize| length - 1 - step;
                        first_match(values_back(workbook, *vector), place, length, matches)
                    }
                };
            }
            Source::Values { read, length } => (read, *length),
        };
        let ends_in_match = read.len() < length && matches(ValueRef::Blank);
        match from {
            SearchFrom::First => read
                .iter()
                .position(|value| matches(value.into()))
                .or(ends_in_match.then_some(read.len())),
            SearchFrom::Last if ends_in_match => Some(length - 1),
            SearchFrom::Last => read.iter().rposition(|value| matches(value.into())),
        }
    }

    /// The first or last value equal to `lookup_value`, or the next smaller or larger one, in a
    /// line of `whole` cells: those after the line, cut to the used area, are blank.
    pub(crate) fn neighbour(
        &mut self,
        model: &Model,
        lookup_value: &CalcResult,
        whole: usize,
        from: SearchFrom,
        is_larger: bool,
    ) -> Option<usize> {
        self.read_whole(model);
        let found = self.neighbour_in_line(model, lookup_value, from, is_larger);
        let is_blank = |value: &CalcResult| matches!(value, CalcResult::EmptyCell);
        let seeks_blank = is_blank(lookup_value);
        if whole <= self.length() || !(is_larger || seeks_blank) {
            return found;
        }
        let first_after = match from {
            SearchFrom::First => self.length(),
            SearchFrom::Last => whole - 1,
        };
        let Some(index) = found else {
            return Some(first_after);
        };
        let is_blank_found = is_blank(&self.value(model, index));
        let is_after = match from {
            SearchFrom::First => seeks_blank && !is_blank_found,
            SearchFrom::Last => seeks_blank || is_blank_found,
        };
        Some(if is_after { first_after } else { index })
    }

    fn neighbour_in_line(
        &self,
        model: &Model,
        lookup_value: &CalcResult,
        from: SearchFrom,
        is_larger: bool,
    ) -> Option<usize> {
        let sought = if is_larger { 1 } else { -1 };
        let length = self.length();
        let mut nearest: Option<(usize, Cow<'_, CalcResult>)> = None;
        for step in 0..length {
            let index = match from {
                SearchFrom::First => step,
                SearchFrom::Last => length - 1 - step,
            };
            let value = self.value(model, index);
            let order = compare_neighbours(&value, lookup_value);
            if order == 0 {
                return Some(index);
            }
            let is_nearer = order == sought
                && nearest
                    .as_ref()
                    .is_none_or(|(_, nearest)| compare_neighbours(nearest, &value) == sought);
            if is_nearer {
                nearest = Some((index, value));
            }
        }
        nearest.map(|(index, _)| index)
    }
}

// `values` come in the order of the search, whose steps `place` turns into offsets and back. A place
// among the `length` ones that has no cell is blank.
fn first_match<'a>(
    values: impl Iterator<Item = (usize, ValueRef<'a>)>,
    place: impl Fn(usize) -> usize,
    length: usize,
    matches: &dyn Fn(ValueRef<'_>) -> bool,
) -> Option<usize> {
    let finds_blanks = matches(ValueRef::Blank);
    let mut step = 0;
    for (offset, value) in values {
        if finds_blanks && place(step) != offset {
            break;
        }
        if matches(value) {
            return Some(offset);
        }
        step = place(offset) + 1;
    }
    (finds_blanks && step < length).then(|| place(step))
}

impl Model<'_> {
    /// Reading a cell evaluates it when it is pending, and finds a circle when it is being
    /// evaluated. A search that read only the cells it compares would do so in another order, or
    /// not at all, which changes the value of a circle: a vector with such cells is read whole
    /// first. Its cells are final for the next searches, unless a circle or a spill was met.
    pub(crate) fn searched_line(
        &mut self,
        vector: Vector,
        between: BetweenSearches,
    ) -> SearchedLine {
        // A spill that those cells bring while the spills are being put in order must not reach the
        // searches after it, as it does not reach the values already read.
        let may_change = between == BetweenSearches::Cells && self.spill_reads.is_running();
        if !may_change && self.holds_final_values(vector) {
            // Every cell counts for the limit on the work of a name, so what is refused does not
            // depend on how the cells are searched.
            self.count_cells_read(vector.length() as usize);
            return SearchedLine::reading(Source::Cells(vector));
        }
        let before = (self.range_totals.times_forgotten(), self.circular_hits);
        let mut read = Vec::new();
        for offset in 0..vector.length() {
            // Asked for each cell: evaluating the one before may have spilled below.
            if offset >= self.length_with_cells(vector) {
                break;
            }
            read.push(self.evaluate_cell(vector.at(offset)));
        }
        let length = vector.length().max(0) as usize;
        self.count_cells_read(length - read.len());
        if length > 0 && before == (self.range_totals.times_forgotten(), self.circular_hits) {
            self.range_totals.keep_final(vector);
        }
        SearchedLine::reading(Source::Values { read, length })
    }

    // How many cells there are up to the last row of the sheet; those after them are blank.
    fn length_with_cells(&self, vector: Vector) -> i32 {
        self.workbook
            .worksheets
            .get(vector.sheet() as usize)
            .and_then(|worksheet| worksheet.sheet_data.last_row())
            .map_or(0, |last_row| vector.length_to_row(last_row))
    }
}
