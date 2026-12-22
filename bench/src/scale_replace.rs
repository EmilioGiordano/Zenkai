use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, anyhow, bail};
use zenkai_engine::find::{
    Case, Extent, LookIn, Matcher, Replaced, Scope, Search, SearchOrder, replace_all, search,
};
use zenkai_engine::{Engine, RecalcMode, Workbook, YearlessDates, open_xlsx};
use zenkai_types::{CellPos, Language, Range, RowIdx, SheetId, ShownValues};

use crate::scale_filter::Criterion;
use crate::scale_memory as mem;
use crate::scale_spans::{self, Recorder};

const SHEET: SheetId = SheetId(0);
const DIGEST_THREADS: u32 = 8;
const DATES: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};

struct Before<'a> {
    session: bool,
    filter: Option<Criterion<'a>>,
    rest: Option<&'a Path>,
}

fn before<'a>(args: &'a [&'a str]) -> Result<Before<'a>> {
    let mut asked = Before {
        session: false,
        filter: None,
        rest: None,
    };
    let mut rest = args;
    loop {
        rest = match rest {
            [] => return Ok(asked),
            ["--session", rest @ ..] => {
                asked.session = true;
                rest
            }
            ["--filter", column, value, rest @ ..] => {
                asked.filter = Some(Criterion::parse(column, value)?);
                rest
            }
            ["--rest", dump, rest @ ..] => {
                asked.rest = Some(Path::new(dump));
                rest
            }
            _ => bail!("expected --session, --filter <col> <value> or --rest <dump>"),
        };
    }
}

fn scope(within: &str, end: CellPos) -> Result<Scope> {
    if within == "sheet" {
        return Ok(Scope::Sheets(vec![SHEET]));
    }
    let column = Criterion::parse(within, "")?.column;
    let cells = Range::new(
        CellPos::new(RowIdx::default(), column),
        CellPos::new(end.row, column),
    );
    Ok(Scope::Selection(SHEET, vec![cells]))
}

// The file as it is, or after the edits of the session the app was timed in.
pub fn run(path: &Path, within: &str, find: &str, with: &str, args: &[&str]) -> Result<()> {
    let asked = before(args)?;
    let recorder = scale_spans::install()?;
    let stage = recorder.begin("open");
    let mut workbook = open_xlsx(path)
        .with_context(|| format!("opening {}", path.display()))?
        .workbook;
    let end = workbook.used_end(SHEET);
    stage.end(&format!("used_end={end}"));
    if asked.session {
        write_session(&recorder, &mut workbook, end)?;
    }
    if let Some(filter) = &asked.filter {
        hide_others(&recorder, &mut workbook, end, filter)?;
    }
    mem::check_cap("replace")?;

    let matcher =
        Matcher::new(find, Case::Ignore, Extent::Part).ok_or_else(|| anyhow!("nothing to find"))?;
    let scope = scope(within, end)?;
    let never = AtomicBool::new(false);
    let stage = recorder.begin("find");
    let asked_for = Search {
        matcher: matcher.clone(),
        look_in: LookIn::Formulas,
        order: SearchOrder::ByRows,
        scope: scope.clone(),
        language: DATES.language,
    };
    let found = search(&workbook, &asked_for, &never).map_err(|_| anyhow!("cancelled"))?;
    stage.end(&format!("matches={}", found.found.len()));

    let original = digest(&workbook);
    let stage = recorder.begin("replace");
    let (replaced, result) = replace_all(&mut workbook, &matcher, with, &scope, DATES, &never);
    workbook.warm_used_areas();
    let mode = workbook.last_recalculation();
    let counts = match replaced {
        Replaced::All { cells, skipped } => Some((cells, skipped)),
        _ => None,
    };
    let (cells, skipped) = counts.unwrap_or_default();
    stage.end(&format!("cells={cells} skipped={skipped} recalc={mode:?}"));
    result?;
    let matched = cells + skipped;
    let agrees = match found.more {
        // Find stops listing at its own limit, so past it only the lower bound is known.
        true => matched > found.found.len(),
        false => matched == found.found.len(),
    };
    if counts.is_none() || !agrees {
        bail!(
            "{cells} cells replaced and {skipped} skipped of {} found",
            found.found.len()
        );
    }
    if mode == RecalcMode::Full {
        bail!("the replace recalculated the whole workbook");
    }
    mem::check_cap("replace")?;
    let written = digest(&workbook);

    let stage = recorder.begin("undo");
    let profile = workbook.undo_profiled()?;
    stage.end(&format!("recalc={:?}", profile.mode));
    if digest(&workbook) != original {
        bail!("undo did not give back every cell");
    }
    let stage = recorder.begin("redo");
    let profile = workbook.redo_profiled()?;
    stage.end(&format!("recalc={:?}", profile.mode));
    if digest(&workbook) != written {
        bail!("redo did not give back every cell");
    }
    if let Some(dump) = asked.rest {
        rest(&recorder, workbook, dump, written)?;
    }
    println!(
        "process peak_commit_mb={:.0}",
        mem::to_mb(mem::peak_commit_bytes()?)
    );
    Ok(())
}

// The workbook put to rest on disk with the step in its history, and woken again.
fn rest(recorder: &Recorder, workbook: Workbook, dump: &Path, written: u64) -> Result<()> {
    let stage = recorder.begin("hibernate");
    let kept = workbook.hibernate(dump)?;
    let dump_mb = mem::to_mb(std::fs::metadata(dump)?.len());
    stage.end(&format!("dump_mb={dump_mb:.0}"));
    drop(workbook);
    let stage = recorder.begin("wake");
    let woken = Workbook::wake(dump, &kept);
    std::fs::remove_file(dump)?;
    let mut woken = woken?;
    stage.end("");
    woken.undo()?;
    woken.redo()?;
    if digest(&woken) != written {
        bail!("the woken workbook did not undo and redo the replace");
    }
    Ok(())
}

fn enter(workbook: &mut Workbook, at: &str, text: &str) -> Result<()> {
    let pos = CellPos::parse_a1(at).ok_or_else(|| anyhow!("bad cell {at}"))?;
    Ok(workbook.set_input(SHEET, pos, text)?)
}

fn write_session(recorder: &Recorder, workbook: &mut Workbook, end: CellPos) -> Result<()> {
    let stage = recorder.begin("session");
    let last = end.row.get() + 1;
    enter(workbook, "H1", &format!("=SUM(D2:D{last})"))?;
    enter(
        workbook,
        "H2",
        &format!("=SUMIF(B2:B{last},\"City10\",D2:D{last})"),
    )?;
    enter(
        workbook,
        "H3",
        &format!("=COUNTIFS(B2:B{last},\"City10\",D2:D{last},\">5000\")"),
    )?;
    enter(
        workbook,
        "H4",
        &format!("=XLOOKUP(A{last},A2:A{last},D2:D{last})"),
    )?;
    enter(
        workbook,
        "H5",
        &format!("=VLOOKUP(A{last},A2:F{last},4,FALSE)"),
    )?;
    let filled =
        Range::parse_a1(&format!("G2:G{last}")).ok_or_else(|| anyhow!("no rows to fill"))?;
    workbook.fill_with(SHEET, filled.start, "=D2*2", filled)?;
    enter(workbook, "H6", &format!("=SUM(G2:G{last})"))?;
    enter(workbook, "D2", "12345")?;
    stage.end("");
    Ok(())
}

fn hide_others(
    recorder: &Recorder,
    workbook: &mut Workbook,
    end: CellPos,
    filter: &Criterion,
) -> Result<()> {
    let stage = recorder.begin("filter");
    let table = Range::new(CellPos::default(), end);
    workbook.toggle_auto_filter(SHEET, table)?;
    let shown = ShownValues {
        values: vec![filter.value.to_string()],
        blanks: false,
    };
    workbook.set_column_filter(SHEET, filter.column, Some(shown))?;
    let hidden = workbook.skipped_rows(SHEET, table)?.len();
    stage.end(&format!("hidden_rows={hidden}"));
    Ok(())
}

// What every cell of the sheet holds, shows and is formatted as, and the row heights.
fn digest(workbook: &Workbook) -> u64 {
    let end = workbook.used_end(SHEET);
    let rows = end.row.get() + 1;
    let share = rows.div_ceil(DIGEST_THREADS);
    let mut hasher = DefaultHasher::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..rows)
            .step_by(share as usize)
            .map(|first| {
                scope.spawn(move || {
                    let mut hasher = DefaultHasher::new();
                    let last = (first + share).min(rows) - 1;
                    let cells = Range::new(
                        CellPos::new(RowIdx::clamped(i64::from(first)), Default::default()),
                        CellPos::new(RowIdx::clamped(i64::from(last)), end.col),
                    );
                    for pos in cells.positions() {
                        let view = workbook.cell(SHEET, pos);
                        workbook.input(SHEET, pos).hash(&mut hasher);
                        (view.text, &view.style.num_fmt).hash(&mut hasher);
                    }
                    hasher.finish()
                })
            })
            .collect();
        for worker in workers {
            // A worker that panicked counts as a difference instead of as nothing read.
            worker.join().ok().hash(&mut hasher);
        }
    });
    for (row, height) in workbook.sizes(SHEET).rows {
        (row.get(), height.to_bits()).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_flags_are_an_error() {
        assert!(before(&["--session", "--filter", "C", "P-1"]).is_ok());
        assert!(before(&["--filter", "C"]).is_err());
        assert!(before(&["--sesion"]).is_err());
        assert!(before(&["--rest"]).is_err());
    }

    // Stages read committed memory, which the bench measures on Windows and Linux only.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn the_stage_runs_on_a_small_table() {
        let _peak = crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        let sheet = book.add_worksheet();
        for (col, header) in (0u16..).zip(["Id", "City", "Product", "Units", "Price", "Code"]) {
            sheet.write_string(0, col, header).unwrap();
        }
        for row in 1..=40u32 {
            let city = format!("City{:02}", 8 + row % 4);
            let product = format!("P-{:05}", row % 10);
            sheet.write_number(row, 0, f64::from(row)).unwrap();
            sheet.write_string(row, 1, city).unwrap();
            sheet.write_string(row, 2, product).unwrap();
            for col in 3..6u16 {
                sheet.write_number(row, col, f64::from(row * 100)).unwrap();
            }
        }
        book.save(&path).unwrap();
        run(&path, "B", "City10", "CityX", &["--session"]).unwrap();
        run(
            &path,
            "sheet",
            "City",
            "Town",
            &["--filter", "C", "P-00003"],
        )
        .unwrap();
        assert!(run(&path, "B", "Village", "x", &[]).is_err());
        let dump = dir.path().join("table.zkh");
        run(
            &path,
            "B",
            "City",
            "Town",
            &["--rest", dump.to_str().unwrap()],
        )
        .unwrap();
        assert!(!dump.exists());
    }
}
