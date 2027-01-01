use std::time::Instant;

use anyhow::{Result, bail};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::scale_memory as mem;
use crate::scale_stage::{emit, ms};

const SHEET: SheetId = SheetId(0);
const DATA_ROWS: u32 = 1_000_000;

pub fn at(row: u32, column: u32) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(column)),
    )
}

pub fn fill_down(workbook: &mut Workbook, column: u32, rows: u32, input: &str) -> Result<f64> {
    let from = at(0, column);
    let start = Instant::now();
    workbook.fill_with(SHEET, from, input, Range::new(from, at(rows - 1, column)))?;
    Ok(ms(start))
}

// A million numbers in A, `shares` formulas that divide by the total of the column and a
// running sum of `running` rows, each filled down in one step.
pub fn run(shares: u32, running: u32) -> Result<()> {
    if !(1..=DATA_ROWS).contains(&shares) || !(1..=DATA_ROWS).contains(&running) {
        bail!("shares and running rows must be between 1 and {DATA_ROWS}");
    }
    let mut workbook = Workbook::new_empty()?;
    fill_down(&mut workbook, 0, DATA_ROWS, "0.1")?;
    let shares_ms = fill_down(&mut workbook, 1, shares, "=A1/SUM(A:A)")?;
    let running_ms = fill_down(&mut workbook, 2, running, "=SUM($A$1:A1)")?;
    mem::check_cap("totals")?;
    for (rows, column) in [(shares, 1), (running, 2)] {
        let text = workbook.cell(SHEET, at(rows - 1, column)).text;
        if text.parse::<f64>().is_err() {
            bail!("the last total of column {column} shows '{text}'");
        }
    }
    emit("shares_ms", shares_ms);
    emit("running_ms", running_ms);
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_outside_the_data_are_refused() {
        assert!(run(0, 1).is_err());
        assert!(run(1, 0).is_err());
        assert!(run(1, DATA_ROWS + 1).is_err());
    }
}
