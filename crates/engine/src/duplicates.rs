use ironcalc::base::RemoveDuplicatesError;
use zenkai_types::{ColIdx, Range};

use crate::error::EngineError;
use crate::model::position;

// The header row is never compared nor moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderRow {
    Absent,
    Present,
}

impl HeaderRow {
    pub(crate) fn rows(self) -> i32 {
        match self {
            HeaderRow::Absent => 0,
            HeaderRow::Present => 1,
        }
    }
}

// Counted in rows of the range below its header row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovedRows {
    pub removed: u32,
    pub remaining: u32,
    pub hidden_removed: u32,
}

impl From<ironcalc::base::RemovedRows> for RemovedRows {
    fn from(rows: ironcalc::base::RemovedRows) -> RemovedRows {
        RemovedRows {
            removed: rows.removed,
            remaining: rows.remaining,
            hidden_removed: rows.hidden_removed,
        }
    }
}

fn block(row: i32, column: i32, width: i32, height: i32) -> Range {
    Range::new(
        position(row, column),
        position(row + height - 1, column + width - 1),
    )
}

pub(crate) fn engine_error(error: RemoveDuplicatesError) -> EngineError {
    match error {
        RemoveDuplicatesError::NoKeyColumns => EngineError::NoKeyColumns,
        RemoveDuplicatesError::KeyColumnOutside(column) => {
            EngineError::KeyColumnOutside(ColIdx::clamped(i64::from(column) - 1))
        }
        RemoveDuplicatesError::MergedCells {
            row,
            column,
            width,
            height,
        } => EngineError::MergedCells(block(row, column, width, height)),
        RemoveDuplicatesError::ArrayInRange {
            row,
            column,
            width,
            height,
        } => EngineError::ArrayInRange(block(row, column, width, height)),
        RemoveDuplicatesError::TooManyCells => EngineError::DuplicateKeysTooLarge,
        RemoveDuplicatesError::Model(message) => EngineError::Rejected(message),
    }
}
