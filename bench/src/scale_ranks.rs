use std::time::Instant;

use anyhow::{Result, bail};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{Range, SheetId};

use crate::scale_memory as mem;
use crate::scale_stage::{emit, ms};
use crate::scale_totals::{at, fill_down};

const SHEET: SheetId = SheetId(0);
const MAX_ROWS: u32 = 1_000_000;

// The numbers from 1 to `rows` in column A, out of order, and each function over all of them:
// one formula alone, then `formulas` filled down in one step.
pub fn run(formulas: u32, rows: u32) -> Result<()> {
    if !(1..=MAX_ROWS).contains(&rows) || !(1..=rows).contains(&formulas) {
        bail!("there must be 1 to {MAX_ROWS} rows, and 1 to as many formulas as rows");
    }
    let mut workbook = Workbook::new_empty()?;
    // A prime that divides no count of rows below it, so every number comes up once.
    let numbers: Vec<Vec<String>> = (0..u64::from(rows))
        .map(|row| vec![(row * 7_919_003 % u64::from(rows) + 1).to_string()])
        .collect();
    workbook.set_inputs(SHEET, at(0, 0), &numbers)?;
    drop(numbers);
    let range = format!("A$1:A${rows}");
    let functions = [
        ("rank", format!("=RANK(A1,{range})")),
        ("median", format!("=MEDIAN({range})")),
        ("large", format!("=LARGE({range},ROW())")),
    ];
    for (column, (name, formula)) in (2..).zip(&functions) {
        let alone_ms = fill_down(&mut workbook, column + 10, 1, formula)?;
        workbook.clear(SHEET, Range::single(at(0, column + 10)))?;
        let all_ms = fill_down(&mut workbook, column, formulas, formula)?;
        mem::check_cap("ranks")?;
        emit(&format!("{name}_alone_ms"), alone_ms);
        emit(&format!("{name}_ms"), all_ms);
    }
    let start = Instant::now();
    workbook.set_input(SHEET, at(rows - 1, 0), "0.5")?;
    emit("edit_ms", ms(start));
    let largest = workbook.cell(SHEET, at(0, 4)).text;
    let last = workbook.cell(SHEET, at(formulas - 1, 2)).text;
    if largest.parse::<u32>().is_err() || last.parse::<u32>().is_err() {
        bail!("the formulas show '{largest}' and '{last}'");
    }
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_formulas_than_rows_are_refused() {
        assert!(run(0, 10).is_err());
        assert!(run(11, 10).is_err());
        assert!(run(1, MAX_ROWS + 1).is_err());
    }

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_small_range_is_ranked() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        run(10, 100).unwrap();
    }
}
