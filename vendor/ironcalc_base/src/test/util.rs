#![allow(clippy::unwrap_used)]

use std::cell::Cell as Counter;

use crate::dependency_index::CellKey;
use crate::expressions::types::{Area, CellReferenceIndex};
use crate::model::Model;
use crate::types::Cell;
use crate::user_model::recalculation::Edits;

pub fn new_empty_model<'a>() -> Model<'a> {
    Model::new_empty("model", "en", "UTC", "en").unwrap()
}

thread_local! {
    static CELLS_READ: Counter<u64> = const { Counter::new(0) };
    static CELLS_PASSED: Counter<u64> = const { Counter::new(0) };
}

pub(crate) fn note_cell_read() {
    CELLS_READ.with(|read| read.set(read.get() + 1));
}

pub(crate) fn note_cell_passed() {
    CELLS_PASSED.with(|passed| passed.set(passed.get() + 1));
}

/// How many times `run` looked at the value of a cell where it is, without copying it.
pub(crate) fn cells_passed_by(run: impl FnOnce()) -> u64 {
    let before = CELLS_PASSED.with(Counter::get);
    run();
    CELLS_PASSED.with(Counter::get) - before
}

/// How many times `run` copied the value of a cell, having evaluated it or not.
pub(crate) fn cells_read_by(run: impl FnOnce()) -> u64 {
    let before = CELLS_READ.with(Counter::get);
    run();
    CELLS_READ.with(Counter::get) - before
}

pub(crate) fn edits_of(cells: &[CellKey]) -> Edits {
    Edits {
        cells: cells.to_vec(),
        ..Edits::default()
    }
}

impl<'a> Model<'a> {
    pub fn _parse_reference(&self, cell: &str) -> CellReferenceIndex {
        if cell.contains('!') {
            self.parse_reference(cell).unwrap()
        } else {
            let sheet_name = self.get_worksheets_properties()[0].name.clone();
            self.parse_reference(&format!("{sheet_name}!{cell}"))
                .unwrap()
        }
    }
    pub fn _set(&mut self, cell: &str, value: &str) {
        let cell_reference = self._parse_reference(cell);
        let column = cell_reference.column;
        let row = cell_reference.row;
        self.set_user_input(cell_reference.sheet, row, column, value.to_string())
            .unwrap();
    }
    pub fn _has_formula(&self, cell: &str) -> bool {
        self._get_formula_opt(cell).is_some()
    }
    pub fn _get_formula(&self, cell: &str) -> String {
        self._get_formula_opt(cell).unwrap_or_default()
    }
    fn _get_formula_opt(&self, cell: &str) -> Option<String> {
        let cell_reference = self._parse_reference(cell);
        let column = cell_reference.column;
        let row = cell_reference.row;
        self.get_cell_formula(cell_reference.sheet, row, column)
            .unwrap()
    }
    pub fn _get_text_at(&self, sheet: u32, row: i32, column: i32) -> String {
        self.get_formatted_cell_value(sheet, row, column).unwrap()
    }
    pub fn _get_text(&self, cell: &str) -> String {
        let CellReferenceIndex { sheet, row, column } = self._parse_reference(cell);
        self._get_text_at(sheet, row, column)
    }
    pub fn _get_cell(&self, cell: &str) -> &Cell {
        let cell_reference = self._parse_reference(cell);
        let worksheet = self.workbook.worksheet(cell_reference.sheet).unwrap();
        worksheet
            .cell(cell_reference.row, cell_reference.column)
            .unwrap()
    }

    pub fn _cell_clear_contents(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<(), String> {
        let area = Area {
            sheet,
            row,
            column,
            width: 1,
            height: 1,
        };
        self.range_clear_contents(&area)
    }

    pub fn _cell_clear_all(&mut self, sheet: u32, row: i32, column: i32) -> Result<(), String> {
        let area = Area {
            sheet,
            row,
            column,
            width: 1,
            height: 1,
        };
        self.range_clear_all(&area)
    }
}
