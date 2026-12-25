use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use zenkai_engine::{
    Blanks, EditProfile, Engine, EngineError, FillMode, MAX_FILL_CELLS, Orientation, PasteContent,
    Workbook, YearlessDates, open_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
// Column D, which every formula reads on its own row.
const SOURCE_COLUMN: i64 = 3;
// A header, the row the formula is written in and one to fill.
const MIN_ROWS: u32 = 3;
// Read for a typed day and month only, which a formula never is.
const NO_DATE: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};

// The command of the app that puts one formula in a whole column, by the engine function it
// calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    // Ctrl+D.
    Down,
    // The fill handle, dragged or double clicked.
    Handle,
    // Ctrl+Enter with the column selected.
    Typed,
    // One copied cell pasted over the selected column.
    Pasted,
}

impl Way {
    pub fn parse(text: &str) -> Result<Way> {
        match text {
            "down" => Ok(Way::Down),
            "handle" => Ok(Way::Handle),
            "enter" => Ok(Way::Typed),
            "paste" => Ok(Way::Pasted),
            _ => bail!("fill a column with down, handle, enter or paste, not {text}"),
        }
    }
}

// Runs one step and reports its time; the text the step returns goes with the report.
pub type Measure<'a> =
    dyn FnMut(&'static str, &mut dyn FnMut() -> Result<String>) -> Result<()> + 'a;

struct Column {
    first: CellPos,
    filled: Range,
    end: CellPos,
}

// Fills the column after the last used one of the first sheet with `=D2*2`, `=D3*2`... in
// at most `limit` rows, undoes it and redoes it. Every row is checked after each step,
// outside its time.
pub fn run(path: &Path, way: Way, limit: Option<u32>, measure: &mut Measure<'_>) -> Result<()> {
    let mut opened = None;
    measure("open", &mut || {
        let workbook = open_xlsx(path)
            .with_context(|| format!("opening {}", path.display()))?
            .workbook;
        let end = workbook.used_end(SHEET);
        opened = Some((workbook, end));
        Ok(format!("used_end={end}"))
    })?;
    let (mut workbook, end) = opened.context("the file was not opened")?;
    let column = column_after(end, way, limit)?;

    if way != Way::Typed {
        workbook.set_input(SHEET, column.first, &formula_in(column.first.row))?;
        workbook.warm_used_areas();
    }
    let copied = (way == Way::Pasted)
        .then(|| workbook.copy(SHEET, Range::single(column.first)))
        .transpose()?;
    measure("fill", &mut || {
        let started = Instant::now();
        match (way, &copied) {
            (Way::Down, _) => {
                workbook.fill(SHEET, Range::new(column.first, column.filled.end), true)?
            }
            (Way::Handle, _) => workbook.extend(
                SHEET,
                Range::single(column.first),
                Range::new(column.first, column.filled.end),
                FillMode::Auto,
            )?,
            (Way::Typed, _) => workbook.fill_typed(
                SHEET,
                column.first,
                &formula_in(column.first.row),
                column.filled,
                NO_DATE,
            )?,
            (Way::Pasted, Some(copied)) => {
                workbook.paste_special(
                    SHEET,
                    column.filled,
                    copied,
                    PasteContent::All,
                    Orientation::AsCopied,
                    Blanks::Paste,
                )?;
            }
            (Way::Pasted, None) => bail!("nothing was copied"),
        }
        let edited = started.elapsed();
        let started = Instant::now();
        workbook.warm_used_areas();
        Ok(format!(
            "cells={} edit_and_recalc_ms={:.1} warm_used_areas_ms={:.1}",
            column.filled.cell_count(),
            ms(edited),
            ms(started.elapsed()),
        ))
    })?;
    column.check("fill", &workbook, true)?;
    measure("undo", &mut || {
        replay(&mut workbook, Workbook::undo_profiled)
    })?;
    column.check("undo", &workbook, false)?;
    measure("redo", &mut || {
        replay(&mut workbook, Workbook::redo_profiled)
    })?;
    column.check("redo", &workbook, true)
}

fn column_after(end: CellPos, way: Way, limit: Option<u32>) -> Result<Column> {
    let source = ColIdx::clamped(SOURCE_COLUMN);
    let column = end.col.offset(1);
    if end.col < source || column == end.col || end.row.get() + 1 < MIN_ROWS {
        bail!(
            "the first sheet needs {MIN_ROWS} rows, to be used up to column {} at least and a \
             free column after its last",
            source.letters()
        );
    }
    let first = CellPos::new(RowIdx::clamped(1), column);
    let from = match way {
        Way::Typed => first,
        Way::Down | Way::Handle | Way::Pasted => CellPos::new(first.row.offset(1), column),
    };
    let most = limit.map_or(MAX_FILL_CELLS, u64::from).min(MAX_FILL_CELLS);
    if most == 0 {
        bail!("there are no rows to fill");
    }
    let last = from.row.offset(most as i64 - 1).min(end.row);
    Ok(Column {
        first,
        filled: Range::new(from, CellPos::new(last, column)),
        end,
    })
}

fn formula_in(row: RowIdx) -> String {
    let source = ColIdx::clamped(SOURCE_COLUMN).letters();
    format!("={source}{}*2", row.get() + 1)
}

fn replay(
    workbook: &mut Workbook,
    step: impl FnOnce(&mut Workbook) -> Result<EditProfile, EngineError>,
) -> Result<String> {
    let profile = step(workbook)?;
    Ok(format!(
        "edit_ms={:.1} recalc_ms={:.1} recalc={:?} warm_used_areas_ms={:.1}",
        ms(profile.edit),
        ms(profile.recalculation),
        profile.mode,
        ms(profile.warm_used_areas),
    ))
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

impl Column {
    fn check(&self, step: &str, workbook: &Workbook, filled: bool) -> Result<()> {
        let alone = self.filled.start == self.first;
        let end = workbook.used_end(SHEET);
        let last_column = if filled || !alone {
            self.first.col
        } else {
            self.end.col
        };
        if end != CellPos::new(self.end.row, last_column) {
            bail!("{step}: the sheet ends at {end}");
        }
        let source = ColIdx::clamped(SOURCE_COLUMN);
        for row in (0..=i64::from(self.end.row.get())).map(RowIdx::clamped) {
            let at = CellPos::new(row, self.first.col);
            let written = (at == self.first && !alone) || (filled && self.filled.contains(at));
            let (formula, value) = if written {
                let read = workbook.cell(SHEET, CellPos::new(row, source)).number;
                (formula_in(row), read.map(|read| read * 2.0))
            } else {
                (String::new(), None)
            };
            let input = workbook.input(SHEET, at);
            if input != formula {
                bail!("{step}: {at} holds {input:?} instead of {formula:?}");
            }
            let shown = workbook.cell(SHEET, at).number;
            if value.is_some() && shown != value {
                bail!("{step}: {at} is {shown:?} instead of {value:?}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAYS: [&str; 4] = ["down", "handle", "enter", "paste"];

    fn table(rows: u32, columns: u16) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        let sheet = book.add_worksheet();
        for column in 0..columns {
            sheet.write_string(0, column, "Header").unwrap();
            for row in 1..rows {
                sheet
                    .write_number(row, column, f64::from(row) * 1.25)
                    .unwrap();
            }
        }
        book.save(&path).unwrap();
        (dir, path)
    }

    fn steps(path: &Path, way: Way, limit: Option<u32>) -> Result<Vec<String>> {
        let mut steps = Vec::new();
        run(path, way, limit, &mut |name, step| {
            steps.push(format!("{name} {}", step()?));
            Ok(())
        })?;
        Ok(steps)
    }

    #[test]
    fn every_way_fills_undoes_and_redoes() {
        let (_dir, path) = table(40, 6);
        for (text, cells) in WAYS.into_iter().zip([38, 38, 39, 38]) {
            let way = Way::parse(text).unwrap();
            let all = steps(&path, way, None).unwrap();
            assert_eq!(all.len(), 4, "{text}");
            assert!(
                all[1].starts_with(&format!("fill cells={cells} ")),
                "{text}"
            );
            let some = steps(&path, way, Some(5)).unwrap();
            assert!(some[1].starts_with("fill cells=5 "), "{text}");
        }
        assert!(Way::parse("up").is_err());
    }

    #[test]
    fn a_sheet_without_room_is_refused() {
        let (_dir, short) = table(2, 6);
        assert!(steps(&short, Way::Down, None).is_err());
        let (_dir, narrow) = table(5, 3);
        assert!(steps(&narrow, Way::Down, None).is_err());
        let (_dir, fits) = table(3, 4);
        steps(&fits, Way::Down, None).unwrap();
        assert!(steps(&fits, Way::Down, Some(0)).is_err());
    }

    #[test]
    fn the_check_tells_a_row_that_was_not_filled() {
        let (_dir, path) = table(10, 4);
        let mut book = open_xlsx(&path).unwrap().workbook;
        let column = column_after(book.used_end(SHEET), Way::Down, None).unwrap();
        book.set_input(SHEET, column.first, "=D2*2").unwrap();
        column.check("undo", &book, false).unwrap();
        assert!(column.check("fill", &book, true).is_err());
        book.fill(SHEET, Range::new(column.first, column.filled.end), true)
            .unwrap();
        column.check("fill", &book, true).unwrap();
        assert!(column.check("undo", &book, false).is_err());
        // The same value through another formula.
        let at = CellPos::parse_a1("E7").unwrap();
        book.set_input(SHEET, at, "=2*D7").unwrap();
        assert!(column.check("fill", &book, true).is_err());
    }
}
