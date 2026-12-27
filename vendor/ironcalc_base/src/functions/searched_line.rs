use std::borrow::Cow;

use crate::{
    calc_result::CalcResult,
    lookup_indexes::{SearchFrom, Vector},
    model::Model,
};

use super::util::{compare_neighbours, ValueRef};

/// What a call evaluates between the first of its searches in a row or column and the last.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BetweenSearches {
    Nothing,
    /// The cells of the results, which may spill over the ones searched.
    Results,
}

/// The row or column that a call of a lookup function searches, blank where it has no cell.
pub(crate) enum SearchedLine {
    /// Settled cells, read only as they are compared.
    Cells(Vector),
    /// The values, or those before the blank cells that end the line.
    Values {
        read: Vec<CalcResult>,
        length: usize,
    },
}

impl SearchedLine {
    pub(crate) fn of_values(read: Vec<CalcResult>) -> SearchedLine {
        let length = read.len();
        SearchedLine::Values { read, length }
    }

    pub(crate) fn length(&self) -> usize {
        match self {
            SearchedLine::Cells(vector) => vector.length() as usize,
            SearchedLine::Values { length, .. } => *length,
        }
    }

    pub(crate) fn value(&self, model: &Model, index: usize) -> Cow<'_, CalcResult> {
        match self {
            SearchedLine::Cells(vector) => Cow::Owned(model.settled_value(vector.at(index as i32))),
            SearchedLine::Values { read, .. } => match read.get(index) {
                Some(value) => Cow::Borrowed(value),
                None => Cow::Owned(CalcResult::EmptyCell),
            },
        }
    }

    /// The first or last value that passes `matches`.
    pub(crate) fn position(
        &self,
        model: &Model,
        from: SearchFrom,
        matches: &dyn Fn(ValueRef<'_>) -> bool,
    ) -> Option<usize> {
        let (read, length) = match self {
            SearchedLine::Cells(vector) => return model.settled_position(*vector, from, matches),
            SearchedLine::Values { read, length } => (read, *length),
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
        &self,
        model: &Model,
        lookup_value: &CalcResult,
        whole: usize,
        from: SearchFrom,
        is_larger: bool,
    ) -> Option<usize> {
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

impl Model<'_> {
    /// The cells of `vector` for the searches of one call.
    ///
    /// Reading a cell evaluates it when it is pending, and finds a circle when it is being
    /// evaluated. A search that read only the cells it compares would do so in another order, or
    /// not at all, which changes the value of a circle: a vector with such cells is read whole
    /// first. That settles it for the next searches, unless a circle or a spill was met.
    pub(crate) fn searched_line(
        &mut self,
        vector: Vector,
        between: BetweenSearches,
    ) -> SearchedLine {
        // A spill that a result brings while the spills are being put in order must not reach the
        // searches after it, as it does not reach the values already read.
        let may_change = between == BetweenSearches::Results && self.spill_reads.is_running();
        if !may_change && self.is_settled(vector) {
            // Every cell counts for the limit on the work of a name, so what is refused does not
            // depend on how the cells are searched.
            self.count_cells_read(vector.length() as usize);
            return SearchedLine::Cells(vector);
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
            self.range_totals.keep_settled(vector);
        }
        SearchedLine::Values { read, length }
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
