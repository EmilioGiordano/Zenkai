use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::scale_fill;
use crate::scale_filter::{self, Criterion};
use crate::scale_hibernate;
use crate::scale_memory as mem;
use crate::scale_ranks;
use crate::scale_reads;
use crate::scale_replace;
use crate::scale_rows::{self, FormulaColumn};
use crate::scale_sort::{self, Cells};
use crate::scale_spans;
use crate::scale_spills;
use crate::scale_totals;

const SHEET: SheetId = SheetId(0);

pub fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub fn emit(key: &str, value: f64) {
    println!("{key}={value:.1}");
}

pub fn run(args: &[&str]) -> Result<()> {
    match args {
        ["open", file] => open_stage(Path::new(file)),
        ["steady", file] => steady_stage(Path::new(file)),
        ["fill", "--rows", rows] => fill_stage(rows.parse().map_err(|e| anyhow!("bad rows: {e}"))?),
        ["fill", file, way] => fill_file_stage(Path::new(file), way, None),
        ["fill", file, way, "--rows", rows] => fill_file_stage(
            Path::new(file),
            way,
            Some(rows.parse().map_err(|e| anyhow!("bad rows: {e}"))?),
        ),
        ["edit-save", file, "--out", out] => edit_save_stage(Path::new(file), Path::new(out)),
        ["move-save", file, "--out", out] => move_save_stage(Path::new(file), Path::new(out)),
        ["save", file, "--out", out] => save_stage(Path::new(file), Path::new(out)),
        [
            "filter",
            file,
            first_column,
            first_value,
            second_column,
            second_value,
        ] => scale_filter::run(
            Path::new(file),
            &Criterion::parse(first_column, first_value)?,
            &Criterion::parse(second_column, second_value)?,
        ),
        ["replace", file, within, find, with, before @ ..] => {
            scale_replace::run(Path::new(file), within, find, with, before)
        }
        ["reads", file] => scale_reads::run(Path::new(file)),
        ["rows", file] => scale_rows::run(Path::new(file), FormulaColumn::None),
        ["rows", file, "--formulas"] => scale_rows::run(Path::new(file), FormulaColumn::AfterLast),
        ["hibernate", "--rows", rows, "--out", out] => scale_hibernate::run(
            rows.parse().map_err(|e| anyhow!("bad rows: {e}"))?,
            Path::new(out),
        ),
        ["sort", "--rows", rows, formulas @ ..] => {
            let cells = match formulas {
                [] => Cells::Values,
                ["--formulas"] => Cells::WithFormulas,
                _ => bail!("sort takes --rows <n> and --formulas"),
            };
            scale_sort::run(rows.parse().map_err(|e| anyhow!("bad rows: {e}"))?, cells)
        }
        ["totals", "--shares", shares, "--running", running] => scale_totals::run(
            shares.parse().map_err(|e| anyhow!("bad shares: {e}"))?,
            running.parse().map_err(|e| anyhow!("bad running: {e}"))?,
        ),
        ["ranks", "--formulas", formulas, "--rows", rows] => scale_ranks::run(
            formulas.parse().map_err(|e| anyhow!("bad formulas: {e}"))?,
            rows.parse().map_err(|e| anyhow!("bad rows: {e}"))?,
        ),
        ["spills", "--lookups", lookups, "--rows", rows] => scale_spills::run(
            lookups.parse().map_err(|e| anyhow!("bad lookups: {e}"))?,
            rows.parse().map_err(|e| anyhow!("bad rows: {e}"))?,
        ),
        _ => bail!(
            "usage: scale-stage open <file> | steady <file> | fill --rows <n> | \
             fill <file> <down|handle|enter|paste> [--rows <n>] | \
             edit-save <file> --out <file> | move-save <file> --out <file> | \
             save <file> --out <file> | \
             filter <file> <col> <value> <col> <value> | \
             replace <file> <col|sheet> <find> <with> [--session] [--filter <col> <value>] | \
             reads <file> | rows <file> [--formulas] | \
             hibernate --rows <n> --out <dump file> | \
             sort --rows <n> [--formulas] | \
             totals --shares <n> --running <n> | \
             spills --lookups <n> --rows <n> | \
             ranks --formulas <n> --rows <n>"
        ),
    }
}

fn fill_file_stage(path: &Path, way: &str, rows: Option<u32>) -> Result<()> {
    let recorder = scale_spans::install()?;
    let way = scale_fill::Way::parse(way)?;
    scale_fill::run(path, way, rows, &mut |name, step| {
        let stage = recorder.begin(name);
        let extra = step()?;
        stage.end(&extra);
        mem::check_cap(name)
    })?;
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

fn open_workbook(path: &Path) -> Result<(Workbook, f64)> {
    let start = Instant::now();
    let opened = open_xlsx(path)?;
    let open_ms = ms(start);
    mem::check_cap("open")?;
    Ok((opened.workbook, open_ms))
}

fn open_stage(path: &Path) -> Result<()> {
    let (_, open_ms) = open_workbook(path)?;
    emit("open_ms", open_ms);
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

fn steady_stage(path: &Path) -> Result<()> {
    // The workbook stays alive while the rest reading is taken; measuring
    // after the drop would report allocator residue instead of rest memory.
    let (_workbook, open_ms) = open_workbook(path)?;
    emit("open_ms", open_ms);
    emit("steady_commit_mb", mem::to_mb(mem::current_commit_bytes()?));
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

// A formula column filled down N rows in a fresh workbook, through the app's fill path.
fn fill_stage(rows: u32) -> Result<()> {
    if rows == 0 || u64::from(rows) > 1_000_000 {
        bail!("fill rows must be between 1 and 1000000");
    }
    let mut workbook = Workbook::new_empty()?;
    let from = CellPos::new(RowIdx::clamped(0), ColIdx::clamped(0));
    let range = Range::new(
        from,
        CellPos::new(RowIdx::clamped(i64::from(rows) - 1), ColIdx::clamped(0)),
    );
    let start = Instant::now();
    workbook.fill_with(SHEET, from, "=B1*2", range)?;
    let fill_ms = ms(start);
    mem::check_cap("fill")?;
    emit("fill_ms", fill_ms);
    emit("fill_rows", f64::from(rows));
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

fn edit_save_stage(path: &Path, out: &Path) -> Result<()> {
    let (mut workbook, open_ms) = open_workbook(path)?;
    let at = CellPos::new(RowIdx::clamped(0), ColIdx::clamped(0));
    let start = Instant::now();
    workbook.set_input(SHEET, at, "1")?;
    let edit_ms = ms(start);
    let save_ms = save_to(workbook, out)?;
    mem::check_cap("edit-save")?;
    emit("open_ms", open_ms);
    emit("edit_ms", edit_ms);
    emit("save_ms", save_ms);
    emit("edit_save_ms", edit_ms + save_ms);
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

// One row inserted near the top of the first sheet, which every other sheet's content
// either survives or loses, then the save that writes the result.
fn move_save_stage(path: &Path, out: &Path) -> Result<()> {
    let (mut workbook, open_ms) = open_workbook(path)?;
    let start = Instant::now();
    workbook.insert_rows(SHEET, RowIdx::clamped(1), 1)?;
    let move_ms = ms(start);
    let save_ms = save_to(workbook, out)?;
    mem::check_cap("move-save")?;
    emit("open_ms", open_ms);
    emit("move_ms", move_ms);
    emit("save_ms", save_ms);
    emit("move_save_ms", move_ms + save_ms);
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

fn save_stage(path: &Path, out: &Path) -> Result<()> {
    let (workbook, open_ms) = open_workbook(path)?;
    let save_ms = save_to(workbook, out)?;
    mem::check_cap("save")?;
    emit("open_ms", open_ms);
    emit("save_ms", save_ms);
    emit("peak_commit_mb", mem::to_mb(mem::peak_commit_bytes()?));
    Ok(())
}

// The corpus file is never touched: bytes go to a temp path through the atomic save.
fn save_to(workbook: Workbook, out: &Path) -> Result<f64> {
    let start = Instant::now();
    let snapshot = workbook.save_snapshot(out, SaveTarget::Copy)?;
    save_xlsx(snapshot).with_context(|| format!("saving {}", out.display()))?;
    Ok(ms(start))
}

pub fn out_path(workdir: &Path, case: &str, stage: &str) -> PathBuf {
    workdir.join(format!("{case}.{stage}.xlsx"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_stage_is_an_error() {
        assert!(run(&["wipe", "everything"]).is_err());
        assert!(run(&["fill", "--rows", "many"]).is_err());
        assert!(run(&["fill", "--rows", "0"]).is_err());
    }

    #[test]
    fn save_outputs_stay_beside_their_case_and_stage() {
        let workdir = Path::new("/tmp/work");
        assert_eq!(
            out_path(workdir, "a.xlsx", "save"),
            Path::new("/tmp/work/a.xlsx.save.xlsx")
        );
    }
}
