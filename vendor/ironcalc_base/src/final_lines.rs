use std::collections::HashMap;

use crate::{
    calc_result::CalcResult,
    dependency_index::CellKey,
    expressions::types::CellReferenceIndex,
    functions::util::ValueRef,
    lookup_indexes::{Line, SearchFrom, Vector},
    model::{CellState, Model},
    types::Cell,
};

// How many rows and columns are remembered; past it they are forgotten and found again. An entry
// is 20 bytes and its map at most doubles it, so this is about 170 KB.
const MAX_LINES: usize = 4096;

// Reading one of these cells evaluates nothing and gives the same whenever it is read while the
// evaluation runs, so a lookup may read only those it compares.
#[derive(Default)]
pub(crate) struct FinalLines {
    // The first and last places of one stretch of each.
    kept: HashMap<Line, (i32, i32)>,
    #[cfg(test)]
    walks: u32,
}

impl FinalLines {
    fn unknown(&self, vector: Vector) -> Option<Vector> {
        let (line, first, last) = vector.place();
        let Some(&(from, to)) = self.kept.get(&line) else {
            return Some(vector);
        };
        if from <= first && last <= to {
            None
        } else if (from..=to + 1).contains(&first) {
            Some(vector.between(to + 1, last))
        } else if (from - 1..=to).contains(&last) {
            Some(vector.between(first, from - 1))
        } else {
            Some(vector)
        }
    }

    pub(crate) fn keep(&mut self, vector: Vector) {
        let (line, first, last) = vector.place();
        if self.kept.len() >= MAX_LINES && !self.kept.contains_key(&line) {
            self.kept = HashMap::new();
        }
        let (from, to) = self.kept.entry(line).or_insert((first, last));
        if first <= *to + 1 && *from <= last + 1 {
            *from = first.min(*from);
            *to = last.max(*to);
        } else if last - first > *to - *from {
            (*from, *to) = (first, last);
        }
    }

    #[cfg(test)]
    pub(crate) fn note_walk(&mut self) {
        self.walks += 1;
    }
}

impl Model<'_> {
    pub(crate) fn holds_final_values(&mut self, vector: Vector) -> bool {
        if !self.range_totals.is_enabled() || vector.length() < 1 {
            return false;
        }
        let Some(unknown) = self.range_totals.final_lines().unknown(vector) else {
            return true;
        };
        let is_final = if self.lists_what_is_pending(unknown.length()) {
            self.cells.iter().all(|(key, state)| {
                matches!(state, CellState::Evaluated) || unknown.offset_of(*key).is_none()
            })
        } else {
            #[cfg(test)]
            self.range_totals.note_walk();
            self.has_only_final_cells(unknown)
        };
        if is_final {
            self.range_totals.keep_final(vector);
        }
        is_final
    }

    // In an incremental evaluation `cells` has every formula left to evaluate, and an array among
    // them ends in a full one. Reading it is cheaper than reading more cells than it has.
    fn lists_what_is_pending(&self, cells: i32) -> bool {
        self.range_totals.lists_pending() && self.cells.len() as i64 <= i64::from(cells)
    }

    fn has_only_final_cells(&self, vector: Vector) -> bool {
        let Some(worksheet) = self.workbook.worksheets.get(vector.sheet() as usize) else {
            return false;
        };
        // A formula cell holds an index into the formulas of its sheet, and a spill comes from one.
        if worksheet.shared_formulas.is_empty() {
            return true;
        }
        let (first, last) = vector.corners();
        worksheet
            .sheet_data
            .iter_between(first, last)
            .all(|(row, column, cell)| self.is_cell_final((vector.sheet(), row, column), cell))
    }

    fn is_cell_final(&self, key: CellKey, cell: &Cell) -> bool {
        // Reading a cell of an array evaluates its anchor.
        if let Some((row, column)) = cell.spill_anchor() {
            let (sheet, _, _) = key;
            let anchor = self
                .workbook
                .worksheets
                .get(sheet as usize)
                .and_then(|worksheet| worksheet.sheet_data.get(row, column));
            return anchor.is_none_or(|anchor| {
                anchor.spill_anchor().is_none()
                    && self.is_formula_final((sheet, row, column), anchor)
            });
        }
        self.is_formula_final(key, cell)
    }

    fn is_formula_final(&self, key: CellKey, cell: &Cell) -> bool {
        !cell.has_formula()
            || cell.is_cached_value()
            || matches!(self.cell_state(key, cell), Some(CellState::Evaluated))
    }

    // Only for a cell of a vector that holds final values, where evaluating it gives the same.
    pub(crate) fn final_value(&self, reference: CellReferenceIndex) -> CalcResult {
        #[cfg(test)]
        crate::test::util::note_cell_read();
        self.workbook
            .worksheets
            .get(reference.sheet as usize)
            .and_then(|worksheet| worksheet.sheet_data.get(reference.row, reference.column))
            .map_or(CalcResult::EmptyCell, |cell| {
                self.get_cell_value(cell, reference)
            })
    }

    /// The values of the cells there are in `vector`, which holds final values, with their offsets.
    pub(crate) fn values_in(
        &self,
        vector: Vector,
    ) -> impl Iterator<Item = (usize, ValueRef<'_>)> + '_ {
        let strings = &self.workbook.shared_strings;
        let (first, last) = vector.corners();
        self.workbook
            .worksheets
            .get(vector.sheet() as usize)
            .into_iter()
            .flat_map(move |worksheet| worksheet.sheet_data.iter_between(first, last))
            .filter_map(move |(row, column, cell)| {
                let offset = vector.offset_of((vector.sheet(), row, column))?;
                Some((offset as usize, ValueRef::of_cell(cell, strings)))
            })
    }

    // Only for a vector that holds final values.
    pub(crate) fn final_position(
        &self,
        vector: Vector,
        from: SearchFrom,
        matches: &dyn Fn(ValueRef<'_>) -> bool,
    ) -> Option<usize> {
        let sheet_data = &self
            .workbook
            .worksheets
            .get(vector.sheet() as usize)?
            .sheet_data;
        let strings = &self.workbook.shared_strings;
        let is_match = |offset: &i32| {
            let CellReferenceIndex { row, column, .. } = vector.at(*offset);
            let cell = sheet_data.get(row, column);
            matches(cell.map_or(ValueRef::Blank, |cell| ValueRef::of_cell(cell, strings)))
        };
        let finds_blanks = matches(ValueRef::Blank);
        // Without blanks to find, only the cells there are can match.
        let end = match sheet_data.last_row() {
            Some(last_row) if !finds_blanks => vector.length_to_row(last_row),
            _ => vector.length(),
        };
        let offset = match from {
            SearchFrom::First if finds_blanks => (0..end).find(is_match),
            SearchFrom::First => {
                let (first, last) = vector.corners();
                sheet_data
                    .iter_between(first, last)
                    .find(|(_, _, cell)| matches(ValueRef::of_cell(cell, strings)))
                    .and_then(|(row, column, _)| vector.offset_of((vector.sheet(), row, column)))
            }
            SearchFrom::Last => (0..end).rev().find(is_match),
        };
        offset.map(|offset| offset as usize)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::mem::size_of;

    use super::{FinalLines, Line, MAX_LINES};
    use crate::expressions::types::CellReferenceIndex;
    use crate::lookup_indexes::Vector;
    use crate::model::CellState;
    use crate::test::util::new_empty_model;

    fn rows(first: i32, last: i32) -> Vector {
        in_column(1, first, last)
    }

    fn in_column(column: i32, first: i32, last: i32) -> Vector {
        let start = CellReferenceIndex {
            sheet: 0,
            row: first,
            column,
        };
        Vector::down(start, last - first + 1)
    }

    #[test]
    fn only_the_cells_not_known_are_looked_at() {
        let mut lines = FinalLines::default();
        assert_eq!(lines.unknown(rows(5, 9)), Some(rows(5, 9)));
        lines.keep(rows(5, 9));
        assert_eq!(lines.unknown(rows(5, 9)), None);
        assert_eq!(lines.unknown(rows(6, 8)), None);
        assert_eq!(lines.unknown(rows(6, 12)), Some(rows(10, 12)));
        assert_eq!(lines.unknown(rows(10, 12)), Some(rows(10, 12)));
        assert_eq!(lines.unknown(rows(1, 4)), Some(rows(1, 4)));
        assert_eq!(lines.unknown(rows(1, 7)), Some(rows(1, 4)));
        assert_eq!(lines.unknown(rows(1, 12)), Some(rows(1, 12)));
        assert_eq!(lines.unknown(rows(11, 12)), Some(rows(11, 12)));
        assert_eq!(lines.unknown(in_column(2, 5, 9)), Some(in_column(2, 5, 9)));
        let row = CellReferenceIndex {
            sheet: 0,
            row: 1,
            column: 5,
        };
        assert_eq!(
            lines.unknown(Vector::across(row, 2)),
            Some(Vector::across(row, 2))
        );
    }

    #[test]
    fn stretches_that_touch_are_joined_and_of_two_apart_the_longer_stays() {
        let mut lines = FinalLines::default();
        lines.keep(rows(5, 9));
        lines.keep(rows(10, 12));
        lines.keep(rows(3, 4));
        assert_eq!(lines.unknown(rows(3, 12)), None);
        lines.keep(rows(20, 21));
        assert_eq!(lines.unknown(rows(3, 12)), None);
        lines.keep(rows(20, 90));
        assert_eq!(lines.unknown(rows(20, 90)), None);
        assert_eq!(lines.unknown(rows(3, 12)), Some(rows(3, 12)));
    }

    #[test]
    fn no_more_lines_are_kept_than_fit_their_memory() {
        let mut lines = FinalLines::default();
        let most = MAX_LINES as i32;
        for column in 1..=most {
            lines.keep(in_column(column, 1, 2));
        }
        assert_eq!(lines.kept.len(), MAX_LINES);
        lines.keep(in_column(most, 3, 4));
        assert_eq!(lines.kept.len(), MAX_LINES);
        lines.keep(in_column(most + 1, 1, 2));
        assert_eq!(lines.kept.len(), 1);
        let slots = (MAX_LINES * 8 / 7).next_power_of_two();
        let bytes = slots * (size_of::<(Line, (i32, i32))>() + 1);
        assert!(bytes <= 175_000, "{bytes} bytes");
    }

    #[test]
    fn a_vector_is_final_once_its_formulas_and_spills_are_evaluated() {
        let mut model = new_empty_model();
        model._set("A1", "1");
        model._set("A2", "=1+1");
        model._set("A9", "=SEQUENCE(3)");
        model.evaluate();
        assert!(model.holds_final_values(rows(1, 20)));

        // As when a full evaluation starts.
        model.settled = false;
        model.range_totals.start();
        assert!(model.holds_final_values(rows(3, 8)));
        assert!(!model.holds_final_values(rows(1, 2)));
        assert!(!model.holds_final_values(rows(10, 10)));
        model.cells.insert((0, 2, 1), CellState::Evaluating);
        assert!(!model.holds_final_values(rows(1, 2)));
        model.cells.insert((0, 2, 1), CellState::Evaluated);
        assert!(model.holds_final_values(rows(1, 8)));
        model.cells.insert((0, 9, 1), CellState::Evaluated);
        assert!(model.holds_final_values(rows(1, 1_048_576)));

        // Known until a spill writes cells.
        model.cells.clear();
        assert!(model.holds_final_values(rows(1, 1_048_576)));
        model.range_totals.forget();
        assert!(!model.holds_final_values(rows(1, 1_048_576)));
    }

    #[test]
    fn an_edit_tells_what_is_pending_without_a_walk_of_the_column() {
        let mut model = new_empty_model();
        for row in 1..=50 {
            model._set(&format!("A{row}"), &format!("={row}"));
        }
        model.evaluate();
        model.range_totals.start_incremental();
        model.cells.insert((0, 7, 1), CellState::Pending);
        model.cells.insert((0, 7, 2), CellState::Pending);
        assert!(!model.holds_final_values(rows(1, 50)));
        assert!(model.holds_final_values(rows(8, 50)));
        model.cells.insert((0, 7, 1), CellState::Evaluated);
        assert!(model.holds_final_values(rows(1, 50)));
        assert_eq!(model.range_totals.final_lines().walks, 0);
        model.range_totals.forget();
        // Fewer cells than are pending are read themselves.
        assert!(model.holds_final_values(rows(7, 7)));
        assert_eq!(model.range_totals.final_lines().walks, 1);
    }

    #[test]
    fn a_formula_never_evaluated_is_found_when_none_is_listed_as_pending() {
        let mut model = new_empty_model();
        model._set("A1", "1");
        model.evaluate();
        model._set("A2", "=A1+1");
        assert!(model.cells.is_empty() && model.settled);
        model.range_totals.start();
        assert!(!model.holds_final_values(rows(1, 50)));
    }
}
