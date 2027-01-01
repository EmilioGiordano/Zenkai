mod search;

use std::sync::atomic::{AtomicBool, Ordering};

use ironcalc::base::cell::CellValue;
use ironcalc::base::open_budget::BUDGET_REFUSAL_PREFIX;
use ironcalc::base::types::{ArrayKind, Cell};
use ironcalc::base::{Model, UserModel};
use zenkai_types::{CellPos, SheetId};

use crate::error::EngineError;
use crate::preflight::run_with_engine_stack;
use crate::workbook::{Engine, LANGUAGE, Workbook, col_i32, row_i32};

pub use search::{MAX_ITERATIONS, TOLERANCE};

// Excel's Goal Seek: the Set cell's formula is brought to `target` by changing the number in
// the `change` cell, both on `sheet`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GoalSeek {
    pub sheet: SheetId,
    pub set: CellPos,
    pub target: f64,
    pub change: CellPos,
}

// What a cell holds, as far as Goal Seek is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalCell {
    Formula,
    Number,
    Other,
    InArray,
    Merged,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalSeekEnd {
    pub found: bool,
    // The value the changing cell ends on: the closest one when no solution was found.
    pub input: f64,
    // `input` as typed into the cell to give back exactly the result the search ended on.
    pub input_text: String,
    // The Set cell's value at `input`, or `None` while it is text or an error.
    pub reached: Option<f64>,
    pub reached_text: String,
    pub iterations: u32,
}

impl Workbook {
    pub fn goal_seek_cell(&self, sheet: SheetId, pos: CellPos) -> GoalCell {
        if self.merged(sheet).iter().any(|merged| merged.contains(pos)) {
            return GoalCell::Merged;
        }
        let stored = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .ok()
            .and_then(|worksheet| worksheet.sheet_data.get(row_i32(pos.row), col_i32(pos.col)));
        match stored {
            Some(Cell::CellFormula { .. }) => GoalCell::Formula,
            // A formula that may return an array is stored as a dynamic anchor even when it
            // gives one value.
            Some(Cell::ArrayFormula(array))
                if array.kind == ArrayKind::Dynamic && array.r == (1, 1) =>
            {
                GoalCell::Formula
            }
            Some(Cell::ArrayFormula(_) | Cell::SpillCell(_)) => GoalCell::InArray,
            Some(Cell::NumberCell { .. }) => GoalCell::Number,
            _ => GoalCell::Other,
        }
    }

    // Every trial value goes into a copy of the workbook that is dropped when the search
    // ends, so the workbook itself, its undo history, its autosaves and its saves never see
    // one. The caller writes the final value as an ordinary edit if the user keeps it.
    pub fn goal_seek(
        &self,
        request: GoalSeek,
        cancelled: &AtomicBool,
    ) -> Result<GoalSeekEnd, EngineError> {
        run_with_engine_stack(|| self.search_goal(request, cancelled))
    }

    fn search_goal(
        &self,
        request: GoalSeek,
        cancelled: &AtomicBool,
    ) -> Result<GoalSeekEnd, EngineError> {
        let live = self.model.get_model();
        let mut book = live.workbook.clone();
        // The tables of the workbook stay where the file had them.
        book.tables.clone_from(live.parser_tables());
        let model = Model::from_workbook(book, LANGUAGE).map_err(|reason| {
            if reason.starts_with(BUDGET_REFUSAL_PREFIX) {
                EngineError::TooLarge(reason)
            } else {
                EngineError::Rejected(reason)
            }
        })?;
        let mut scratch = UserModel::from_model(model);
        scratch.evaluate();
        let sheet = request.sheet.0;
        let (set_row, set_col) = (row_i32(request.set.row), col_i32(request.set.col));
        let (change_row, change_col) = (row_i32(request.change.row), col_i32(request.change.col));
        let Ok(CellValue::Number(start)) = scratch
            .get_model()
            .get_cell_value_by_index(sheet, change_row, change_col)
        else {
            return Err(EngineError::Rejected(
                "the cell to change does not hold a number".to_string(),
            ));
        };
        let try_input = |scratch: &mut UserModel<'static>, input: f64| {
            scratch
                .set_user_input(sheet, change_row, change_col, &number_text(input))
                .map_err(EngineError::Rejected)
        };
        let reading = |scratch: &UserModel<'static>| match scratch
            .get_model()
            .get_cell_value_by_index(sheet, set_row, set_col)
        {
            Ok(CellValue::Number(value)) if value.is_finite() => Some(value),
            _ => None,
        };
        let landing = search::search(
            start,
            request.target,
            |input| {
                try_input(&mut scratch, input)?;
                Ok(reading(&scratch))
            },
            || cancelled.load(Ordering::Relaxed),
        )?;
        try_input(&mut scratch, landing.input)?;
        let reached_text = scratch
            .get_formatted_cell_value(sheet, set_row, set_col)
            .map_err(EngineError::Rejected)?;
        Ok(GoalSeekEnd {
            found: landing.found,
            input: landing.input,
            input_text: number_text(landing.input),
            reached: reading(&scratch),
            reached_text,
            iterations: landing.iterations,
        })
    }
}

// Rust prints a float in full, never with an exponent, which the cell parser reads back.
fn number_text(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        value.to_string()
    }
}
