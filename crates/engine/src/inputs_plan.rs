// What a block of rows of mixed lengths writes, worked out before anything is written so a
// block the engine would refuse is refused whole. Every step follows the cells that exist
// or the fields in the block, never the area the widest row spans.
use ironcalc::base::cell_store::CellStore;
use ironcalc::base::types::{ArrayFormulaCell, ArrayKind, Cell};
use zenkai_types::{CellPos, Range};

use crate::error::EngineError;
use crate::model::{for_each_within, position};
use crate::workbook::{col_i32, row_i32};

pub(crate) struct Run<'a> {
    pub origin: CellPos,
    pub rows: &'a [Vec<String>],
}

pub(crate) struct InputsPlan<'a> {
    pub runs: Vec<Run<'a>>,
    // Existing cells right of a short row, inside the block's width, which the block empties.
    pub tail: Vec<CellPos>,
}

pub(crate) fn plan_inputs<'a>(
    sheet_data: &CellStore,
    origin: CellPos,
    rows: &'a [Vec<String>],
    width: usize,
) -> Result<InputsPlan<'a>, EngineError> {
    let mut plan = InputsPlan {
        runs: Vec::new(),
        tail: Vec::new(),
    };
    let mut offset = 0i64;
    for run in rows.chunk_by(|a, b| a.len() == b.len()) {
        let len = run[0].len();
        let first = origin.row.offset(offset);
        let last = origin.row.offset(offset + run.len() as i64 - 1);
        offset += run.len() as i64;
        if len > 0 {
            let covered = Range::new(
                CellPos::new(first, origin.col),
                CellPos::new(last, origin.col.offset(len as i64 - 1)),
            );
            let mut refused = false;
            for_each_within(sheet_data, covered, |row, col, cell| {
                refused |= splits_array(sheet_data, cell, row, col, Some(covered));
            });
            if refused {
                return Err(EngineError::ArrayCellsKept);
            }
            plan.runs.push(Run {
                origin: CellPos::new(first, origin.col),
                rows: run,
            });
        }
        if len < width {
            let uncovered = Range::new(
                CellPos::new(first, origin.col.offset(len as i64)),
                CellPos::new(last, origin.col.offset(width as i64 - 1)),
            );
            let mut refused = false;
            for_each_within(sheet_data, uncovered, |row, col, cell| {
                refused |= splits_array(sheet_data, cell, row, col, None);
                if !matches!(cell, Cell::EmptyCell { .. }) {
                    plan.tail.push(position(row, col));
                }
            });
            if refused {
                return Err(EngineError::ArrayCellsKept);
            }
        }
    }
    Ok(plan)
}

// An array of more than one cell with a cell in `area` that Excel does not let a sort touch: one
// entered with Ctrl+Shift+Enter, or a cached one, which nothing computes again. Also a data table
// of any size, which reads the same inputs wherever its rows go.
pub(crate) fn holds_fixed_array(sheet_data: &CellStore, area: Range) -> bool {
    let mut holds = false;
    for_each_within(sheet_data, area, |_, _, cell| {
        holds |= match cell {
            Cell::ArrayFormula(array) => {
                kept_whole(array) && (array.r != (1, 1) || cell.data_table().is_some())
            }
            Cell::SpillCell(spill) => match sheet_data.get(spill.a.0, spill.a.1) {
                Some(Cell::ArrayFormula(array)) => kept_whole(array),
                Some(anchor) => anchor.is_cached_value(),
                None => false,
            },
            _ => false,
        };
    });
    holds
}

// Whether an array formula of more than one cell, or a data table, fills any cell of `area`, its
// own included.
pub(crate) fn holds_array_cells(sheet_data: &CellStore, area: Range) -> bool {
    let mut holds = false;
    for_each_within(sheet_data, area, |_, _, cell| {
        holds |= match cell {
            Cell::ArrayFormula(array) => array.r != (1, 1) || cell.data_table().is_some(),
            Cell::SpillCell(_) => true,
            _ => false,
        };
    });
    holds
}

pub(crate) fn array_split_by(sheet_data: &CellStore, area: Range) -> Option<Range> {
    let mut split = None;
    for_each_within(sheet_data, area, |row, col, cell| {
        if split.is_none() && splits_array(sheet_data, cell, row, col, Some(area)) {
            let (anchor_row, anchor_col) = match cell {
                Cell::SpillCell(spill) => spill.a,
                _ => (row, col),
            };
            let (width, height) = match sheet_data.get(anchor_row, anchor_col) {
                Some(Cell::ArrayFormula(array)) => array.r,
                _ => (1, 1),
            };
            split = Some(Range::new(
                position(anchor_row, anchor_col),
                position(anchor_row + height - 1, anchor_col + width - 1),
            ));
        }
    });
    split
}

fn kept_whole(array: &ArrayFormulaCell) -> bool {
    array.kind == ArrayKind::Cse || array.v.is_cached()
}

// Mirrors the engine's own refusal to clear part of a Ctrl+Shift+Enter array: it must lie
// wholly inside `inside`. With no area, any cell of such an array is a split. An array that
// keeps a file's cached value counts too: the block's undo records only the block's cells,
// and no evaluation would bring back the rest of it.
fn splits_array(
    sheet_data: &CellStore,
    cell: &Cell,
    row: i32,
    col: i32,
    inside: Option<Range>,
) -> bool {
    let outside = |anchor_row: i32, anchor_col: i32, (width, height): (i32, i32)| {
        inside.is_none_or(|area| {
            anchor_col < col_i32(area.start.col)
                || anchor_row < row_i32(area.start.row)
                || anchor_col + width > col_i32(area.end.col) + 1
                || anchor_row + height > row_i32(area.end.row) + 1
        })
    };
    match cell {
        Cell::ArrayFormula(array) if kept_whole(array) => outside(row, col, array.r),
        Cell::SpillCell(spill) => match sheet_data.get(spill.a.0, spill.a.1) {
            Some(Cell::ArrayFormula(array)) if kept_whole(array) => {
                outside(spill.a.0, spill.a.1, array.r)
            }
            Some(Cell::ArrayFormula(_)) => false,
            _ => true,
        },
        _ => false,
    }
}
