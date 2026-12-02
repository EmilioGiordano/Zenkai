use zenkai_types::{CellPos, Range};

use super::PlannedLine;
use crate::error::EngineError;
use crate::watch::Watch;

// Values written from one top-left cell, row by row.
pub(super) type Block = (CellPos, Vec<Vec<String>>);

// When the runs fill `written` whole (every line as long as the others, no rows hidden
// between them), the values go in as one block; otherwise run by run.
fn covers_whole(written: Range, cells: u64) -> bool {
    written.cell_count() == cells
}

fn value_text(value: f64) -> String {
    format!("{value}")
}

// The texts of every planned value, built before anything is written so `watch` can still
// cancel.
pub(super) fn built(
    lines: &[PlannedLine],
    columns: bool,
    written: Range,
    cells: u64,
    watch: &mut Watch,
) -> Result<Vec<Block>, EngineError> {
    let mut texts: Vec<Vec<String>> = Vec::new();
    for line in lines {
        let mut values = line.values.iter();
        for run in &line.runs {
            let run_texts = values
                .by_ref()
                .take(usize::try_from(run.cell_count()).unwrap_or(usize::MAX))
                .map(|value| {
                    watch.tick(1)?;
                    Ok(value_text(*value))
                })
                .collect::<Result<Vec<_>, EngineError>>()?;
            texts.push(run_texts);
        }
    }
    watch.flush()?;
    if covers_whole(written, cells) {
        let rows = if columns {
            let mut down: Vec<_> = texts.into_iter().map(Vec::into_iter).collect();
            (0..written.rows())
                .map(|_| down.iter_mut().filter_map(Iterator::next).collect())
                .collect()
        } else {
            texts
        };
        return Ok(vec![(written.start, rows)]);
    }
    Ok(lines
        .iter()
        .flat_map(|line| &line.runs)
        .zip(texts)
        .map(|(run, run_texts)| {
            let rows = if columns {
                run_texts.into_iter().map(|text| vec![text]).collect()
            } else {
                vec![run_texts]
            };
            (run.start, rows)
        })
        .collect())
}

// A seed's number format goes to its series. A General seed writes none: every styled cell
// costs about 1.5 KB of undo history, and General is what an unstyled cell shows already.
pub(super) fn number_formats(
    lines: &[PlannedLine],
    written: Range,
    cells: u64,
) -> Vec<(Range, String)> {
    let mut formats = lines.iter().map(|line| &line.format);
    if let Some(first) = formats.next()
        && covers_whole(written, cells)
        && formats.all(|format| format == first)
    {
        return if is_general(first) {
            Vec::new()
        } else {
            vec![(written, first.clone())]
        };
    }
    lines
        .iter()
        .filter(|line| !is_general(&line.format))
        .flat_map(|line| line.runs.iter().map(|run| (*run, line.format.clone())))
        .collect()
}

fn is_general(format: &str) -> bool {
    format.eq_ignore_ascii_case("general")
}
