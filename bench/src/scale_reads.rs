use std::hint::black_box;
use std::path::Path;

use anyhow::{Context, Result};
use zenkai_engine::{Engine, open_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

use crate::scale_memory as mem;
use crate::scale_spans;

const SHEET: SheetId = SheetId(0);
const RANDOM_READS: u32 = 2_000_000;

// Single cells of the first sheet read as the app reads them, at random and then in order:
// what the layout of the cells costs on its own.
pub fn run(path: &Path) -> Result<()> {
    let recorder = scale_spans::install()?;
    let stage = recorder.begin("open");
    let workbook = open_xlsx(path)
        .with_context(|| format!("opening {}", path.display()))?
        .workbook;
    let end = workbook.used_end(SHEET);
    stage.end(&format!(
        "used_end={}{}",
        end.col.letters(),
        end.row.get() + 1
    ));
    mem::check_cap("open")?;
    let read = |row: u64, column: u64| {
        let pos = CellPos::new(RowIdx::clamped(row as i64), ColIdx::clamped(column as i64));
        black_box(workbook.cell(SHEET, pos));
    };
    let (rows, columns) = (u64::from(end.row.get()) + 1, u64::from(end.col.get()) + 1);

    let stage = recorder.begin("random_reads");
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for _ in 0..RANDOM_READS {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        read((state >> 32) % rows, (state & 0xFFFF_FFFF) % columns);
    }
    stage.end(&format!("cells={RANDOM_READS}"));

    let stage = recorder.begin("reads_in_order");
    let last = u64::from(RANDOM_READS).min(rows * columns);
    for cell in 0..last {
        read(cell / columns, cell % columns);
    }
    stage.end(&format!("cells={last}"));
    mem::check_cap("reads_in_order")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_small_sheet_is_read() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("small.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        book.add_worksheet().write_number(3, 2, 1.5).unwrap();
        book.save(&path).unwrap();
        run(&path).unwrap();
    }
}
