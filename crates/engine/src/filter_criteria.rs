// Tests the rows of an AutoFilter against its criteria, which match the text each cell shows
// ignoring case.

use std::collections::{HashMap, HashSet};

use ironcalc::base::Model;
use ironcalc::base::cell_store::CellStore;
use ironcalc::base::types::{AutoFilter, Cell, FilterCriteria};

use crate::per_string::PerString;
use crate::shown_cells::UNREADABLE_CELL;

// What a pass over a filter's rows keeps by shared string takes at most this many bytes in
// each thread: one byte a string for each tested column, so eight columns of a workbook with a
// million strings. A column past it reads each of its cells anew.
pub(crate) const MAX_STRING_MEMO_BYTES: usize = 8 * 1024 * 1024;
// The numbers a pass keeps the answer for in each thread, split among the tested columns: at
// about 50 bytes each with the map's headroom, 3 MB. A column of dates has far fewer.
const MAX_KEPT_NUMBERS: usize = 64 * 1024;

#[derive(Clone, Copy)]
struct MemoLimits {
    string_bytes: usize,
    numbers: usize,
}

const MEMO_LIMITS: MemoLimits = MemoLimits {
    string_bytes: MAX_STRING_MEMO_BYTES,
    numbers: MAX_KEPT_NUMBERS,
};

pub(crate) fn has_style(model: &Model, style: i32) -> bool {
    usize::try_from(style).is_ok_and(|style| style < model.workbook.styles.cell_xfs.len())
}

pub(crate) fn shown_text(model: &Model, cell: &Cell, row: i32, column: i32) -> String {
    model.get_formatted_value_of(cell).unwrap_or_else(|error| {
        tracing::warn!(%error, row, column, "could not read cell");
        UNREADABLE_CELL.to_string()
    })
}

// Which of a filter's criteria a test of its rows reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CriteriaRead {
    All,
    // Every column but this offset, as the column's own list shows.
    AllBut(i32),
    // Only the lists of values, which the engine evaluates.
    Values,
}

struct ColumnValues {
    column: i32,
    values: HashSet<String>,
}

// The criteria of a filter's columns, ready to test rows against. The rules kept from the
// file hide the filter's kept rows, whichever of them hid each one.
pub(crate) struct RowCriteria<'a> {
    non_blank: Vec<ColumnValues>,
    // By column.
    allowing_blank: Vec<ColumnValues>,
    kept_rows: &'a [i32],
}

impl<'a> RowCriteria<'a> {
    pub(crate) fn of(filter: &'a AutoFilter, read: CriteriaRead) -> RowCriteria<'a> {
        let mut criteria = RowCriteria {
            non_blank: Vec::new(),
            allowing_blank: Vec::new(),
            kept_rows: &[],
        };
        for column in &filter.columns {
            if read == CriteriaRead::AllBut(column.column) {
                continue;
            }
            match &column.criteria {
                FilterCriteria::None => {}
                FilterCriteria::Values { values, blank } => {
                    let tested = ColumnValues {
                        column: filter.first_column + column.column,
                        values: values.iter().map(|v| v.to_lowercase()).collect(),
                    };
                    if *blank {
                        criteria.allowing_blank.push(tested);
                    } else {
                        criteria.non_blank.push(tested);
                    }
                }
                FilterCriteria::Kept(_) if read != CriteriaRead::Values => {
                    criteria.kept_rows = &filter.kept_rows;
                }
                FilterCriteria::Kept(_) => {}
            }
        }
        criteria.allowing_blank.sort_by_key(|tested| tested.column);
        criteria
    }

    pub(crate) fn pass_every_row(&self) -> bool {
        self.non_blank.is_empty() && self.allowing_blank.is_empty() && self.kept_rows.is_empty()
    }

    // For a pass over `rows` rows.
    pub(crate) fn tester<'m>(
        &'a self,
        model: &'a Model<'m>,
        sheet_data: &'a CellStore,
        rows: usize,
    ) -> RowTester<'a, 'm> {
        self.tester_within(MEMO_LIMITS, model, sheet_data, rows)
    }

    fn tester_within<'m>(
        &'a self,
        limits: MemoLimits,
        model: &'a Model<'m>,
        sheet_data: &'a CellStore,
        rows: usize,
    ) -> RowTester<'a, 'm> {
        let columns = self.non_blank.len() + self.allowing_blank.len();
        let strings = model.workbook.shared_strings.len();
        let mut string_columns = limits.string_bytes / strings.max(1);
        let max_numbers = limits.numbers / columns.max(1);
        let mut test = |tested: &'a ColumnValues| {
            let keeps_strings = string_columns > 0;
            string_columns = string_columns.saturating_sub(1);
            ColumnTest {
                column: tested.column,
                values: &tested.values,
                keeps_strings,
                by_string: PerString::new(strings, rows),
                max_numbers,
                by_number: HashMap::new(),
            }
        };
        RowTester {
            model,
            sheet_data,
            non_blank: self.non_blank.iter().map(&mut test).collect(),
            allowing_blank: self.allowing_blank.iter().map(&mut test).collect(),
            kept_rows: self.kept_rows,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Blank,
    Listed,
    Unlisted,
}

fn answer(values: &HashSet<String>, text: &str) -> Answer {
    if text.is_empty() {
        Answer::Blank
    } else if values.contains(&text.to_lowercase()) {
        Answer::Listed
    } else {
        Answer::Unlisted
    }
}

struct ColumnTest<'a> {
    column: i32,
    values: &'a HashSet<String>,
    keeps_strings: bool,
    by_string: PerString<Option<Answer>>,
    max_numbers: usize,
    // By bits and style, which decide the text a number shows.
    by_number: HashMap<(u64, i32), Answer>,
}

impl ColumnTest<'_> {
    fn read(&mut self, model: &Model, row: i32, cell: &Cell) -> Answer {
        match cell {
            Cell::EmptyCell { .. } => Answer::Blank,
            // A string shows as it is whatever its format, unless its style does not exist.
            Cell::SharedString { si, s } if self.keeps_strings && has_style(model, *s) => {
                let strings = &model.workbook.shared_strings;
                let Some((at, text)) = usize::try_from(*si)
                    .ok()
                    .and_then(|at| Some((at, strings.get(at)?)))
                else {
                    return Answer::Blank;
                };
                match self.by_string.get_mut(at) {
                    Some(kept) => *kept.get_or_insert_with(|| answer(self.values, text)),
                    None => answer(self.values, text),
                }
            }
            Cell::NumberCell { v, s } => {
                let key = (v.to_bits(), *s);
                if let Some(kept) = self.by_number.get(&key) {
                    return *kept;
                }
                let read = answer(self.values, &shown_text(model, cell, row, self.column));
                if self.by_number.len() < self.max_numbers {
                    self.by_number.insert(key, read);
                }
                read
            }
            _ => answer(self.values, &shown_text(model, cell, row, self.column)),
        }
    }
}

// Tests rows one after another, reading each distinct string or number of a column once. One
// thread each: the answers it keeps are its own.
pub(crate) struct RowTester<'a, 'm> {
    model: &'a Model<'m>,
    sheet_data: &'a CellStore,
    non_blank: Vec<ColumnTest<'a>>,
    allowing_blank: Vec<ColumnTest<'a>>,
    kept_rows: &'a [i32],
}

impl RowTester<'_, '_> {
    // Empty cells pass a blank-allowing list without a read and fail any other list, so
    // work per row follows the cells present in the row rather than the filter's width.
    pub(crate) fn passes(&mut self, row: i32) -> bool {
        if self.kept_rows.binary_search(&row).is_ok() {
            return false;
        }
        for test in &mut self.non_blank {
            let Some(cell) = self.sheet_data.get(row, test.column) else {
                return false;
            };
            if test.read(self.model, row, cell) != Answer::Listed {
                return false;
            }
        }
        if self.allowing_blank.is_empty() {
            return true;
        }
        if self.allowing_blank.len() > 1
            && self.sheet_data.row_len(row) <= self.allowing_blank.len()
        {
            for (column, cell) in self.sheet_data.row_cells(row) {
                let Ok(at) = self
                    .allowing_blank
                    .binary_search_by_key(&column, |test| test.column)
                else {
                    continue;
                };
                if self.allowing_blank[at].read(self.model, row, cell) == Answer::Unlisted {
                    return false;
                }
            }
            return true;
        }
        self.allowing_blank.iter_mut().all(|test| {
            self.sheet_data
                .get(row, test.column)
                .is_none_or(|cell| test.read(self.model, row, cell) != Answer::Unlisted)
        })
    }
}

#[cfg(test)]
mod tests {
    use ironcalc::base::Model;
    use ironcalc::base::types::{AutoFilter, FilterColumn, FilterCriteria};

    use super::{CriteriaRead, MemoLimits, RowCriteria};

    const ROWS: i32 = 40;

    // Rows 2 to 40: column A cycles through five texts, B through eight numbers.
    fn model() -> Model<'static> {
        let mut model = Model::new_empty("memo", "en", "UTC", "en").unwrap();
        for row in 2..=ROWS {
            let text = ["x", "X", "y", "z", ""][row as usize % 5];
            model.set_user_input(0, row, 1, text.to_string()).unwrap();
            model
                .set_user_input(0, row, 2, (row % 8).to_string())
                .unwrap();
        }
        model
    }

    fn filter() -> AutoFilter {
        let column = |column: i32, values: &[&str], blank: bool| FilterColumn {
            column,
            criteria: FilterCriteria::Values {
                values: values.iter().map(|value| value.to_string()).collect(),
                blank,
            },
            hidden_button: false,
            show_button: true,
        };
        AutoFilter {
            first_row: 1,
            first_column: 1,
            last_row: ROWS,
            last_column: 2,
            columns: vec![
                column(0, &["X", "z"], true),
                column(1, &["1", "2", "3", "6"], false),
            ],
            filtered_rows: Vec::new(),
            kept_rows: Vec::new(),
            sort_state: None,
            extensions: String::new(),
        }
    }

    #[test]
    fn what_a_pass_keeps_stops_at_its_limits_and_changes_no_answer() {
        let model = model();
        let sheet_data = &model.workbook.worksheets[0].sheet_data;
        let strings = model.workbook.shared_strings.len();
        let filter = filter();
        let criteria = RowCriteria::of(&filter, CriteriaRead::All);
        let expected: Vec<bool> = (2..=ROWS)
            .map(|row| {
                ["x", "X", "z", ""].contains(&["x", "X", "y", "z", ""][row as usize % 5])
                    && [1, 2, 3, 6].contains(&(row % 8))
            })
            .collect();
        for (string_bytes, numbers, kept) in [
            (0, 0, (0, 0)),
            (strings - 1, 2, (0, 1)),
            (strings, 8, (0, 4)),
            (strings * 2, 16, (strings, 8)),
        ] {
            let limits = MemoLimits {
                string_bytes,
                numbers,
            };
            let mut tester = criteria.tester_within(limits, &model, sheet_data, ROWS as usize);
            let passed: Vec<bool> = (2..=ROWS).map(|row| tester.passes(row)).collect();
            assert_eq!(passed, expected);
            assert_eq!(
                (
                    tester.allowing_blank[0].by_string.len(),
                    tester.non_blank[0].by_number.len()
                ),
                kept
            );
        }
    }

    #[test]
    fn a_few_rows_of_a_workbook_with_many_strings_keep_only_the_strings_they_hold() {
        let mut model = model();
        for row in 1..=4000 {
            model
                .set_user_input(0, row, 5, format!("other {row}"))
                .unwrap();
        }
        let sheet_data = &model.workbook.worksheets[0].sheet_data;
        let filter = filter();
        let criteria = RowCriteria::of(&filter, CriteriaRead::All);
        let mut few = criteria.tester(&model, sheet_data, ROWS as usize);
        let mut every = criteria.tester(&model, sheet_data, usize::MAX);
        for row in 2..=ROWS {
            assert_eq!(few.passes(row), every.passes(row));
        }
        assert!((1..=4).contains(&few.allowing_blank[0].by_string.len()));
        assert_eq!(
            every.allowing_blank[0].by_string.len(),
            model.workbook.shared_strings.len()
        );
    }
}
