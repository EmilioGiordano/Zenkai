#![forbid(unsafe_code)]

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::types::{ArrayKind, Cell, SpillValue, Worksheet};
use crate::Model;

struct ArrayArea {
    anchor: (i32, i32),
    last_row: i32,
    last_column: i32,
}

// An anchor that keeps the value of the file is never evaluated, so nothing would fill its cells.
fn evaluated_arrays(worksheet: &Worksheet) -> Vec<ArrayArea> {
    if worksheet.shared_formulas.is_empty() {
        return Vec::new();
    }
    worksheet
        .sheet_data
        .iter()
        .filter_map(|(row, column, cell)| match cell {
            Cell::ArrayFormula(array)
                if array.kind == ArrayKind::Cse && array.r != (1, 1) && !cell.is_cached_value() =>
            {
                let (width, height) = array.r;
                Some(ArrayArea {
                    anchor: (row, column),
                    last_row: row.saturating_add(height - 1).min(LAST_ROW),
                    last_column: column.saturating_add(width - 1).min(LAST_COLUMN),
                })
            }
            _ => None,
        })
        .collect()
}

impl Model<'_> {
    // Must run before the evaluation: a formula that reads one of these cells then evaluates
    // the array first. The 0 is what a missing cell counts as in a circular reference.
    pub(crate) fn add_missing_array_cells(&mut self) {
        for worksheet in &mut self.workbook.worksheets {
            for area in evaluated_arrays(worksheet) {
                for row in area.anchor.0..=area.last_row {
                    for column in area.anchor.1..=area.last_column {
                        let held = worksheet.sheet_data.get(row, column);
                        if !matches!(held, None | Some(Cell::EmptyCell { .. })) {
                            continue;
                        }
                        let cell = Cell::new_spill_cell(
                            worksheet.get_style(row, column),
                            area.anchor,
                            SpillValue::Number(0.0),
                        );
                        if !worksheet.sheet_data.has_row(row) {
                            self.result_text.add_row();
                        }
                        self.result_text.replace(|| held, &cell);
                        if self.result_text.is_spent() {
                            return;
                        }
                        let room = (area.last_column - column + 1) as usize;
                        worksheet
                            .sheet_data
                            .insert_with_room(row, column, cell, room);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell_store::CellStore;
    use crate::open_budget::{needed_bytes, open_cost, BUDGET_REFUSAL_PREFIX};
    use crate::types::{CachedValue, FormulaValue, Workbook};

    const ROWS: i32 = 1000;

    // A column whose only cell is the anchor of an array formula over ROWS rows.
    fn lone_anchor(value: FormulaValue) -> Workbook {
        let mut model = Model::new_empty("array", "en", "UTC", "en").unwrap();
        model
            .set_user_array_formula(0, 1, 1, 1, ROWS, "=ROW(A1:A1000)")
            .unwrap();
        let mut book = model.workbook;
        let sheet_data = &mut book.worksheets[0].sheet_data;
        let mut anchor = sheet_data.get(1, 1).unwrap().clone();
        let Cell::ArrayFormula(array) = &mut anchor else {
            panic!("{anchor:?}");
        };
        array.v = value;
        *sheet_data = CellStore::new();
        sheet_data.insert(1, 1, anchor);
        book
    }

    fn cells(model: &Model) -> usize {
        model.workbook.worksheets[0].sheet_data.iter().count()
    }

    #[test]
    fn the_cells_added_are_charged_to_the_open_budget() {
        let book = lone_anchor(FormulaValue::Unevaluated);
        let budget = needed_bytes(open_cost(&book));
        let mut model = Model::from_workbook_within(book.clone(), "en", budget).unwrap();
        let error = model.evaluate_opened().unwrap_err();
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX), "{error}");
        assert!(cells(&model) < ROWS as usize);

        let mut model = Model::from_workbook_within(book, "en", budget + 1024 * 1024).unwrap();
        model.evaluate_opened().unwrap();
        assert_eq!(cells(&model), ROWS as usize);
        assert_eq!(model.get_formatted_cell_value(0, ROWS, 1).unwrap(), "1000");
    }

    #[test]
    fn an_array_that_keeps_the_value_of_the_file_gets_no_cells() {
        let kept = FormulaValue::Cached(Box::new(CachedValue::Number(7.0)));
        let mut model = Model::from_workbook(lone_anchor(kept), "en").unwrap();
        model.evaluate_opened().unwrap();
        assert_eq!(cells(&model), 1);
    }
}
