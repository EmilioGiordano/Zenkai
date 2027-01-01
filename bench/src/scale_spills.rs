use std::time::Instant;

use anyhow::{Result, bail};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::scale_memory as mem;
use crate::scale_stage::{emit, ms};

const SHEET: SheetId = SheetId(0);
const MAX_TABLE_ROWS: u32 = 1_000_000;

fn at(row: u32, column: u32) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(column)),
    )
}

// A table of `rows` keys in A with two values each, and `lookups` formulas beside it that
// find keys all over the table and spill both values: filled down in one step, then
// calculated again by an edit of the table.
pub fn run(lookups: u32, rows: u32) -> Result<()> {
    if !(1..=MAX_TABLE_ROWS).contains(&rows) || !(1..=rows).contains(&lookups) {
        bail!(
            "the table must have 1 to {MAX_TABLE_ROWS} rows, and the lookups be 1 to as many as its rows"
        );
    }
    let mut workbook = Workbook::new_empty()?;
    let table: Vec<Vec<String>> = (1..=rows)
        .map(|key| {
            vec![
                key.to_string(),
                (key + 1).to_string(),
                (key + 2).to_string(),
            ]
        })
        .collect();
    workbook.set_inputs(SHEET, at(0, 0), &table)?;
    drop(table);
    let step = rows / lookups;
    let formula = format!("=XLOOKUP(ROW()*{step},$A$1:$A${rows},$B$1:$C${rows})");
    let start = Instant::now();
    workbook.fill_with(
        SHEET,
        at(0, 4),
        &formula,
        Range::new(at(0, 4), at(lookups - 1, 4)),
    )?;
    let fill_ms = ms(start);
    mem::check_cap("spills")?;
    let start = Instant::now();
    workbook.set_input(SHEET, at(rows - 1, 2), "0.5")?;
    let edit_ms = ms(start);
    let last_key = step * lookups;
    let expected = if last_key == rows {
        "0.5".to_string()
    } else {
        (last_key + 2).to_string()
    };
    let text = workbook.cell(SHEET, at(lookups - 1, 5)).text;
    if text != expected {
        bail!("the last lookup spills '{text}' and not '{expected}'");
    }
    emit("fill_ms", fill_ms);
    emit("edit_ms", edit_ms);
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups_outside_the_table_are_refused() {
        assert!(run(0, 10).is_err());
        assert!(run(11, 10).is_err());
        assert!(run(1, MAX_TABLE_ROWS + 1).is_err());
    }

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_small_table_is_looked_up() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        run(10, 100).unwrap();
        run(3, 100).unwrap();
    }
}
