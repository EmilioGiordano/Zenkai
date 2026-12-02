use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use super::{PlannedLine, Seed, SeriesPlan, SeriesReach, Work, blocker, bounding, refused};
use crate::auto_filter::rows_around;
use crate::error::EngineError;
use crate::model::content_cells_within;
use crate::series::{DateUnit, Progression, SeriesRefusal, SeriesRequest, SeriesType, within};
use crate::watch::Watch;
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Value(f64),
    Stop,
    Limit,
}

fn next_value(
    progression: &Progression,
    written: u32,
    stop: Option<f64>,
) -> Result<Next, EngineError> {
    let Some(value) = progression.at(written + 1) else {
        return Ok(Next::Limit);
    };
    match stop {
        // A series that does not move never gets to a Stop value apart from its seed.
        Some(_) if written == 0 && value == progression.seed => {
            Err(refused(SeriesRefusal::Unreachable))
        }
        Some(stop) if !within(value, progression.seed, stop) => Ok(Next::Stop),
        _ => Ok(Next::Value(value)),
    }
}

// Linear and Date by day add a fixed step, so the cells a line fills before its Stop value
// are known without walking it. One less than the quotient, so rounding at the Stop value
// never overstates it; None for the other types and for a step that moves away.
fn cells_before_stop(request: &SeriesRequest, seed: f64, last_serial: f64) -> Option<u64> {
    let calendar = 0.0..=last_serial;
    let stop = match request.kind {
        SeriesType::Linear => request.stop?,
        SeriesType::Date(DateUnit::Day) if calendar.contains(&seed) => {
            request.stop?.clamp(0.0, last_serial)
        }
        _ => return None,
    };
    let steps = ((stop - seed) / request.step).floor();
    (steps.is_finite() && steps >= 1.0).then(|| steps as u64 - 1)
}

impl Workbook {
    // `open` is a single cell along the series, which runs to its Stop value however far.
    pub(super) fn plan_values(
        &self,
        sheet: SheetId,
        request: SeriesRequest,
        columns: bool,
        open: bool,
        seeds: Vec<Seed>,
        watch: &mut Watch,
    ) -> Result<SeriesPlan, EngineError> {
        let range = request.range;
        // Along the series, as row or column numbers: from the cell after the seeds to the
        // end of the selection, or to the edge of the sheet when it is a single cell.
        let (first, last) = match (columns, open) {
            (true, false) => (range.start.row.get() + 1, range.end.row.get()),
            (true, true) => (range.start.row.get() + 1, RowIdx::LAST.get()),
            (false, false) => (
                u32::from(range.start.col.get()) + 1,
                u32::from(range.end.col.get()),
            ),
            (false, true) => (
                u32::from(range.start.col.get()) + 1,
                u32::from(ColIdx::LAST.get()),
            ),
        };
        let visible: Vec<(u32, u32)> = match (columns, first <= last) {
            (_, false) => Vec::new(),
            (false, true) => vec![(first, last)],
            (true, true) => {
                let span = Range::new(
                    CellPos::new(RowIdx::clamped(i64::from(first)), range.start.col),
                    CellPos::new(RowIdx::clamped(i64::from(last)), range.end.col),
                );
                let skipped = self.skipped_rows(sheet, span)?;
                rows_around(span, &skipped)
                    .into_iter()
                    .map(|(from, to)| (from.get(), to.get()))
                    .collect()
            }
        };
        let date_system = self.date_system();
        let positions: u64 = visible
            .iter()
            .map(|(from, to)| u64::from(to - from + 1))
            .sum();
        // Before any line is walked: a line known to run off the sheet, or lines known to
        // need more than the cap between them, are refused at once.
        let mut known = 0u64;
        for value in seeds.iter().filter_map(|seed| seed.value) {
            let Some(cells) = cells_before_stop(&request, value, date_system.last_serial()) else {
                continue;
            };
            if open && cells > positions {
                return Err(refused(SeriesRefusal::PastSheetEdge));
            }
            known += cells.min(positions);
            if known > MAX_FILL_CELLS {
                return Err(refused(SeriesRefusal::TooManyCells));
            }
        }
        let run_of = |seed: CellPos, from: u32, to: u32| {
            if columns {
                Range::new(
                    CellPos::new(RowIdx::clamped(i64::from(from)), seed.col),
                    CellPos::new(RowIdx::clamped(i64::from(to)), seed.col),
                )
            } else {
                Range::new(
                    CellPos::new(seed.row, ColIdx::clamped(i64::from(from))),
                    CellPos::new(seed.row, ColIdx::clamped(i64::from(to))),
                )
            }
        };
        let mut cells = 0u64;
        let mut lines = Vec::with_capacity(seeds.len());
        let mut reach: Option<SeriesReach> = None;
        let mut filled_lines = 0;
        for seed in &seeds {
            let Some(value) = seed.value else {
                return Err(refused(SeriesRefusal::SeedText(seed.pos)));
            };
            if request.stop == Some(value) {
                continue;
            }
            let progression = Progression {
                seed: value,
                kind: request.kind,
                step: request.step,
                date_system,
            };
            let mut runs = Vec::new();
            let mut values = Vec::new();
            let mut written = 0u32;
            let mut ended = None;
            for &(from, to) in &visible {
                let mut at = from;
                while at <= to {
                    let next = next_value(&progression, written, request.stop)?;
                    let Next::Value(value) = next else {
                        ended = Some(next);
                        break;
                    };
                    // The cap counts every line, so no walk goes far past it.
                    if cells + u64::from(written) == MAX_FILL_CELLS {
                        return Err(refused(SeriesRefusal::TooManyCells));
                    }
                    watch.tick(1)?;
                    values.push(value);
                    written += 1;
                    at += 1;
                }
                if at > from {
                    runs.push(run_of(seed.pos, from, at - 1));
                }
                if ended.is_some() {
                    break;
                }
            }
            if open
                && ended.is_none()
                && matches!(
                    next_value(&progression, written, request.stop)?,
                    Next::Value(_)
                )
            {
                return Err(refused(SeriesRefusal::PastSheetEdge));
            }
            cells += u64::from(written);
            if let Some(tail) = runs.last() {
                filled_lines += 1;
                let further = reach.is_none_or(|reach| {
                    if columns {
                        tail.end.row > reach.last.row
                    } else {
                        tail.end.col > reach.last.col
                    }
                });
                if further {
                    reach = Some(SeriesReach {
                        lines: 0,
                        last: tail.end,
                        stopped: ended == Some(Next::Stop),
                    });
                }
            }
            lines.push(PlannedLine {
                runs,
                values,
                format: seed.format.clone(),
            });
        }
        if cells == 0
            && let Some(stop) = request.stop
            && seeds.iter().any(|seed| seed.value != Some(stop))
        {
            return Err(refused(SeriesRefusal::Unreachable));
        }
        let merges = self.merged(sheet);
        let sheet_data = self.sheet_data(sheet)?;
        let mut occupied = 0;
        for run in lines.iter().flat_map(|line| &line.runs) {
            if let Some(refusal) = blocker(&merges, sheet_data, *run) {
                return Err(refused(refusal));
            }
            occupied += content_cells_within(sheet_data, *run).len() as u64;
        }
        watch.flush()?;
        Ok(SeriesPlan {
            written: bounding(lines.iter().flat_map(|line| line.runs.iter().copied())),
            work: Work::Values { lines, columns },
            cells,
            occupied,
            reach: reach.map(|reach| SeriesReach {
                lines: filled_lines,
                ..reach
            }),
        })
    }
}
