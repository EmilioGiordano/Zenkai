// What a sort may and may not do to a sheet, on random sheets. Nothing here reads the order or
// the cells from the code that sorts, so another way to move the rows is held to the same.
#![allow(clippy::unwrap_used)]

mod formulas;
mod hidden_rows;
mod landed_formula;
mod limits;
mod order;
mod package;
mod recalculation;
mod reference;
mod refusals;
mod saves;
mod sheets;
mod state;
mod undo;
mod used_cells;
mod whole_rows;

use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);

fn pos(row: u32, column: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(column)),
    )
}
