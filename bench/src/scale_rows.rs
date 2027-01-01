use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use zenkai_engine::{EditProfile, Engine, EngineError, Workbook, open_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::scale_memory as mem;
use crate::scale_spans::{self, Recorder};

const SHEET: SheetId = SheetId(0);
// Column D, which every formula of `--formulas` reads on its own row.
const SOURCE_COLUMN: i64 = 3;
// A header, the row the stage deletes and one that moves.
const MIN_ROWS: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormulaColumn {
    None,
    AfterLast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rows {
    AsOpened,
    Inserted,
    Deleted,
}

// Row 2 as the sheet numbers it, the first one below the header.
fn edited_row() -> RowIdx {
    RowIdx::clamped(1)
}

// One row inserted and one deleted near the top of the first sheet, with their undo and
// redo. The cells are compared with the ones opened after every step, outside its time.
pub fn run(path: &Path, formulas: FormulaColumn) -> Result<()> {
    let recorder = scale_spans::install()?;

    let stage = recorder.begin("open");
    let mut workbook = open_xlsx(path)
        .with_context(|| format!("opening {}", path.display()))?
        .workbook;
    let end = workbook.used_end(SHEET);
    stage.end(&format!(
        "used_end={}{}",
        end.col.letters(),
        end.row.get() + 1
    ));
    mem::check_cap("open")?;
    if end.row.get() + 1 < MIN_ROWS {
        bail!("the first sheet needs at least {MIN_ROWS} rows");
    }

    let formula_column = match formulas {
        FormulaColumn::None => None,
        FormulaColumn::AfterLast => Some(fill_formulas(&recorder, &mut workbook, end)?),
    };
    let opened = Snapshot::take(&workbook, formula_column);

    edit(&recorder, &mut workbook, "insert", |book| {
        book.insert_rows(SHEET, edited_row(), 1)
    })?;
    opened.check("insert", &workbook, Rows::Inserted)?;
    replay(
        &recorder,
        &mut workbook,
        "insert_undo",
        Workbook::undo_profiled,
    )?;
    opened.check("insert_undo", &workbook, Rows::AsOpened)?;
    replay(
        &recorder,
        &mut workbook,
        "insert_redo",
        Workbook::redo_profiled,
    )?;
    opened.check("insert_redo", &workbook, Rows::Inserted)?;
    replay(
        &recorder,
        &mut workbook,
        "insert_undo_again",
        Workbook::undo_profiled,
    )?;
    opened.check("insert_undo_again", &workbook, Rows::AsOpened)?;

    edit(&recorder, &mut workbook, "delete", |book| {
        book.delete_rows(SHEET, edited_row(), 1)
    })?;
    opened.check("delete", &workbook, Rows::Deleted)?;
    replay(
        &recorder,
        &mut workbook,
        "delete_undo",
        Workbook::undo_profiled,
    )?;
    opened.check("delete_undo", &workbook, Rows::AsOpened)?;

    println!(
        "process peak_commit_mb={:.0}",
        mem::to_mb(mem::peak_commit_bytes()?)
    );
    Ok(())
}

fn fill_formulas(recorder: &Recorder, workbook: &mut Workbook, end: CellPos) -> Result<ColIdx> {
    let source = ColIdx::clamped(SOURCE_COLUMN);
    let column = end.col.offset(1);
    if end.col < source || column == end.col {
        bail!(
            "--formulas needs a sheet used up to column {} at least, with a free column after its last",
            source.letters()
        );
    }
    let from = CellPos::new(edited_row(), column);
    let range = Range::new(from, CellPos::new(end.row, column));
    let stage = recorder.begin("fill_formulas");
    workbook.fill_with(SHEET, from, &formula_in(from.row), range)?;
    stage.end(&format!(
        "column={} rows={}",
        column.letters(),
        range.rows()
    ));
    mem::check_cap("fill_formulas")?;
    Ok(column)
}

fn formula_in(row: RowIdx) -> String {
    let source = ColIdx::clamped(SOURCE_COLUMN).letters();
    format!("={source}{}*2", row.get() + 1)
}

// The engine recalculates inside the call and does not time it apart; the undo and redo of
// the same edit do. The used areas are read again here because the app does it after an edit.
pub fn edit(
    recorder: &Recorder,
    workbook: &mut Workbook,
    name: &'static str,
    change: impl FnOnce(&mut Workbook) -> Result<(), EngineError>,
) -> Result<()> {
    let stage = recorder.begin(name);
    let started = Instant::now();
    change(workbook)?;
    let edit_and_recalc = started.elapsed();
    let started = Instant::now();
    workbook.warm_used_areas();
    stage.end(&format!(
        "edit_and_recalc_ms={:.1} warm_used_areas_ms={:.1}",
        ms(edit_and_recalc),
        ms(started.elapsed()),
    ));
    mem::check_cap(name)
}

pub fn replay(
    recorder: &Recorder,
    workbook: &mut Workbook,
    name: &'static str,
    step: impl FnOnce(&mut Workbook) -> Result<EditProfile, EngineError>,
) -> Result<()> {
    let stage = recorder.begin(name);
    let profile = step(workbook)?;
    stage.end(&format!(
        "edit_ms={:.1} recalc_ms={:.1} recalc={:?} warm_used_areas_ms={:.1}",
        ms(profile.edit),
        ms(profile.recalculation),
        profile.mode,
        ms(profile.warm_used_areas),
    ));
    mem::check_cap(name)
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

// A hash per row instead of its cells: a million rows of text would weigh on the memory the
// stage measures.
struct Snapshot {
    rows: Vec<u64>,
    blank_row: u64,
    last_column: ColIdx,
    formula_column: Option<ColIdx>,
}

impl Snapshot {
    fn take(workbook: &Workbook, formula_column: Option<ColIdx>) -> Snapshot {
        let end = workbook.used_end(SHEET);
        let rows = (0..=end.row.get())
            .map(|row| row_hash(workbook, RowIdx::clamped(i64::from(row)), end.col))
            .collect();
        let below = end.row.offset(1);
        Snapshot {
            rows,
            blank_row: row_hash(workbook, below, end.col),
            last_column: end.col,
            formula_column,
        }
    }

    fn check(&self, step: &str, workbook: &Workbook, rows: Rows) -> Result<()> {
        let edited = edited_row().get() as usize;
        let mut expected = self.rows.clone();
        match rows {
            Rows::AsOpened => {}
            Rows::Inserted => expected.insert(edited, self.blank_row),
            Rows::Deleted => {
                expected.remove(edited);
            }
        }
        let end = workbook.used_end(SHEET);
        if end.row.get() as usize + 1 != expected.len() || end.col != self.last_column {
            bail!(
                "{step}: the sheet ends at {end} instead of {}{}",
                self.last_column.letters(),
                expected.len()
            );
        }
        for (row, expected) in (0i64..).map(RowIdx::clamped).zip(&expected) {
            if row_hash(workbook, row, self.last_column) != *expected {
                bail!("{step}: row {} holds other cells", row.get() + 1);
            }
            let Some(column) = self.formula_column else {
                continue;
            };
            let blank = row.get() == 0 || (rows == Rows::Inserted && row == edited_row());
            let formula = if blank {
                String::new()
            } else {
                formula_in(row)
            };
            let input = workbook.input(SHEET, CellPos::new(row, column));
            if input != formula {
                bail!(
                    "{step}: {}{} holds {input:?} instead of {formula:?}",
                    column.letters(),
                    row.get() + 1
                );
            }
        }
        Ok(())
    }
}

// What was typed in each cell, or what a formula shows: its text follows the rows it reads.
fn row_hash(workbook: &Workbook, row: RowIdx, last_column: ColIdx) -> u64 {
    let mut hasher = DefaultHasher::new();
    for pos in Range::new(
        CellPos::new(row, ColIdx::default()),
        CellPos::new(row, last_column),
    )
    .positions()
    {
        let input = workbook.input(SHEET, pos);
        if input.starts_with('=') {
            workbook.cell(SHEET, pos).text.hash(&mut hasher);
        } else {
            input.hash(&mut hasher);
        }
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: u32, columns: u16) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        let sheet = book.add_worksheet();
        for column in 0..columns {
            sheet
                .write_string(0, column, format!("Header {column}"))
                .unwrap();
            for row in 1..rows {
                if column % 2 == 0 {
                    sheet
                        .write_string(row, column, format!("City{row}"))
                        .unwrap();
                } else {
                    sheet
                        .write_number(row, column, f64::from(row) * 1.25)
                        .unwrap();
                }
            }
        }
        book.save(&path).unwrap();
        (dir, path)
    }

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn every_step_runs_with_and_without_formulas() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (_dir, path) = table(40, 6);
        run(&path, FormulaColumn::None).unwrap();
        run(&path, FormulaColumn::AfterLast).unwrap();
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_sheet_too_small_for_the_steps_is_refused() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (_dir, short) = table(2, 6);
        assert!(run(&short, FormulaColumn::None).is_err());
        let (_dir, narrow) = table(3, 3);
        run(&narrow, FormulaColumn::None).unwrap();
        assert!(run(&narrow, FormulaColumn::AfterLast).is_err());
    }

    #[test]
    fn the_check_tells_a_step_that_left_other_cells() {
        let (_dir, path) = table(10, 4);
        let mut book = open_xlsx(&path).unwrap().workbook;
        let at = |text: &str| CellPos::parse_a1(text).unwrap();
        let column = ColIdx::clamped(4);
        let formulas = Range::new(at("E2"), at("E10"));
        book.fill_with(SHEET, at("E2"), "=D2*2", formulas).unwrap();
        let opened = Snapshot::take(&book, Some(column));
        opened.check("open", &book, Rows::AsOpened).unwrap();
        assert!(opened.check("open", &book, Rows::Inserted).is_err());
        assert!(opened.check("open", &book, Rows::Deleted).is_err());

        book.insert_rows(SHEET, edited_row(), 1).unwrap();
        opened.check("insert", &book, Rows::Inserted).unwrap();
        assert!(opened.check("insert", &book, Rows::AsOpened).is_err());
        book.undo().unwrap();

        book.set_input(SHEET, at("A7"), "other").unwrap();
        assert!(opened.check("edit", &book, Rows::AsOpened).is_err());
        book.undo().unwrap();
        opened.check("undo", &book, Rows::AsOpened).unwrap();

        // The same value through another formula.
        book.set_input(SHEET, at("E7"), "=2*D7").unwrap();
        assert!(opened.check("edit", &book, Rows::AsOpened).is_err());
    }
}
