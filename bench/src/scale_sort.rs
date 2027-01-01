use anyhow::{Result, bail};
use zenkai_engine::{Engine, MAX_SORT_CELLS, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::scale_memory as mem;
use crate::scale_rows::{edit, replay};
use crate::scale_spans;

const SHEET: SheetId = SheetId(0);
const COLUMNS: u32 = 10;
// Seven columns of values stay before them, which they read on their own row.
const FIRST_FORMULA: u32 = 7;
// A prime above any number of rows, so the keys it scatters are all different.
const SCATTER: u64 = 999_983;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cells {
    Values,
    WithFormulas,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Scattered,
    Sorted,
}

struct Table {
    rows: u32,
    cells: Cells,
}

impl Table {
    // The key a row holds is where the sort takes it.
    fn key(&self, row: u32, order: Order) -> u64 {
        match order {
            Order::Scattered => (u64::from(row) + 1) * SCATTER % u64::from(self.rows),
            Order::Sorted => u64::from(row),
        }
    }

    fn input(&self, key: u64, row: u32, column: u32) -> String {
        if self.cells == Cells::WithFormulas && column >= FIRST_FORMULA {
            let row = row + 1;
            return match column - FIRST_FORMULA {
                0 => format!("=A{row}*2"),
                1 => format!("=C{row}&\"x\""),
                _ => format!("=SUM(A{row}:B{row})+$A$1"),
            };
        }
        match column {
            0 => key.to_string(),
            1 => (key % 1000).to_string(),
            2 => format!("City{}", key % 500),
            _ => (key * u64::from(column)).to_string(),
        }
    }

    fn range(&self) -> Range {
        Range::new(at(0, 0), at(self.rows - 1, COLUMNS - 1))
    }

    fn workbook(&self) -> Result<Workbook> {
        let inputs: Vec<Vec<String>> = (0..self.rows)
            .map(|row| {
                let key = self.key(row, Order::Scattered);
                (0..COLUMNS)
                    .map(|column| self.input(key, row, column))
                    .collect()
            })
            .collect();
        Ok(Workbook::from_inputs_with_text(&inputs, |_| false)?)
    }

    // Each value and formula, and what each formula shows.
    fn check(&self, step: &str, workbook: &Workbook, order: Order) -> Result<()> {
        let first_key = self.key(0, order);
        for row in 0..self.rows {
            let key = self.key(row, order);
            for column in 0..COLUMNS {
                let expected = self.input(key, row, column);
                let input = workbook.input(SHEET, at(row, column));
                if input != expected {
                    bail!(
                        "{step}: {} holds {input:?} instead of {expected:?}",
                        at(row, column)
                    );
                }
            }
            if self.cells == Cells::WithFormulas {
                let total = key + key % 1000 + first_key;
                let expected = [
                    (key * 2).to_string(),
                    format!("City{}x", key % 500),
                    total.to_string(),
                ];
                for (column, expected) in (FIRST_FORMULA..).zip(expected) {
                    let shown = workbook.cell(SHEET, at(row, column)).text;
                    if shown != expected {
                        bail!(
                            "{step}: {} shows {shown:?} instead of {expected}",
                            at(row, column)
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

fn at(row: u32, column: u32) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(column)),
    )
}

// A table of ten columns sorted by its first one, then undone and redone. The cells are
// compared with the ones expected after every step, outside its time.
pub fn run(rows: u32, cells: Cells) -> Result<()> {
    let most = MAX_SORT_CELLS / u64::from(COLUMNS);
    if rows < 2 || u64::from(rows) > most {
        bail!("sort rows must be between 2 and {most}");
    }
    let recorder = scale_spans::install()?;
    let table = Table { rows, cells };
    let mut workbook = table.workbook()?;
    mem::check_cap("sort_table")?;
    table.check("sort_table", &workbook, Order::Scattered)?;

    edit(&recorder, &mut workbook, "sort", |book| {
        book.sort(SHEET, table.range(), ColIdx::clamped(0), false)
    })?;
    print_peak("sort")?;
    table.check("sort", &workbook, Order::Sorted)?;
    replay(
        &recorder,
        &mut workbook,
        "sort_undo",
        Workbook::undo_profiled,
    )?;
    print_peak("sort_undo")?;
    table.check("sort_undo", &workbook, Order::Scattered)?;
    replay(
        &recorder,
        &mut workbook,
        "sort_redo",
        Workbook::redo_profiled,
    )?;
    print_peak("sort_redo")?;
    table.check("sort_redo", &workbook, Order::Sorted)
}

// Of the process since it started, so a step that needs less than an earlier one repeats it.
fn print_peak(step: &str) -> Result<()> {
    println!(
        "{step} peak_commit_mb={:.0}",
        mem::to_mb(mem::peak_commit_bytes()?)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn every_step_runs_with_and_without_formulas() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        run(3000, Cells::Values).unwrap();
        run(3000, Cells::WithFormulas).unwrap();
    }

    #[test]
    fn more_rows_than_a_sort_takes_are_refused() {
        assert!(run(1, Cells::Values).is_err());
        assert!(run(100_001, Cells::Values).is_err());
    }

    #[test]
    fn the_check_tells_a_step_that_left_other_cells() {
        let table = Table {
            rows: 50,
            cells: Cells::WithFormulas,
        };
        let mut book = table.workbook().unwrap();
        table.check("table", &book, Order::Scattered).unwrap();
        assert!(table.check("table", &book, Order::Sorted).is_err());
        book.sort(SHEET, table.range(), ColIdx::clamped(0), false)
            .unwrap();
        table.check("sort", &book, Order::Sorted).unwrap();
        for (cell, input) in [((6, 4), "1"), ((6, 8), "=C6&\"x\"")] {
            book.set_input(SHEET, at(cell.0, cell.1), input).unwrap();
            assert!(table.check("edit", &book, Order::Sorted).is_err());
            book.undo().unwrap();
        }
        table.check("undo", &book, Order::Sorted).unwrap();
    }
}
