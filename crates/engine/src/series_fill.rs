use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ironcalc::base::cell_store::CellStore;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ValueKind};

use crate::auto_filter::rows_around;
use crate::error::EngineError;
use crate::fill::FillMode;
use crate::inputs_plan::array_split_by;
use crate::model::content_cells_within;
use crate::series::{Progression, SeriesIn, SeriesRefusal, SeriesRequest, SeriesType, within};
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};

// Cells built between two looks at the cancel flag: a few milliseconds of work.
const CANCEL_CHECK_CELLS: u32 = 4096;

// Where a fill ends, for the notice after it: how many rows or columns got cells, the last
// cell of the longest one, and whether the Stop value ended that one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeriesReach {
    pub lines: u32,
    pub last: CellPos,
    pub stopped: bool,
}

// What a Series request would write, worked out without writing: the replace warning reads
// `occupied` and `written`, the progress reads `cells`.
#[derive(Clone, Debug)]
pub struct SeriesPlan {
    work: Work,
    cells: u64,
    occupied: u64,
    written: Option<Range>,
    reach: Option<SeriesReach>,
}

impl SeriesPlan {
    pub fn cells(&self) -> u64 {
        self.cells
    }

    // Cells holding something that the fill would replace; seeds are never replaced.
    pub fn occupied(&self) -> u64 {
        self.occupied
    }

    // The smallest range holding every cell the fill writes.
    pub fn written(&self) -> Option<Range> {
        self.written
    }

    pub fn reach(&self) -> Option<SeriesReach> {
        self.reach
    }
}

#[derive(Clone, Debug)]
enum Work {
    // Each line is a column of the sheet when `columns`, else a row.
    Values {
        lines: Vec<PlannedLine>,
        columns: bool,
    },
    AutoFill {
        source: Range,
        target: Range,
    },
}

#[derive(Clone, Debug)]
struct PlannedLine {
    progression: Progression,
    // Rows a filter hides lie between runs.
    runs: Vec<Range>,
    format: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Value,
    Stop,
    Limit,
}

struct Seed {
    pos: CellPos,
    // None for a seed only AutoFill continues.
    value: Option<f64>,
    format: String,
}

fn refused(refusal: SeriesRefusal) -> EngineError {
    EngineError::Series(refusal)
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
        _ => Ok(Next::Value),
    }
}

fn blocker(merges: &[Range], sheet_data: &CellStore, run: Range) -> Option<SeriesRefusal> {
    if let Some(merge) = merges.iter().find(|merge| merge.intersects(&run)) {
        return Some(SeriesRefusal::Merged(*merge));
    }
    array_split_by(sheet_data, run).map(SeriesRefusal::Array)
}

fn bounding(runs: impl Iterator<Item = Range>) -> Option<Range> {
    runs.reduce(|all, run| {
        Range::new(
            CellPos::new(
                all.start.row.min(run.start.row),
                all.start.col.min(run.start.col),
            ),
            CellPos::new(all.end.row.max(run.end.row), all.end.col.max(run.end.col)),
        )
    })
}

fn value_text(value: f64) -> String {
    format!("{value}")
}

impl Workbook {
    // Merged cells or part of an array formula a fill writing all of `range` would cut.
    pub fn fill_blocker(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<Option<SeriesRefusal>, EngineError> {
        let merges = self.merged(sheet);
        Ok(blocker(&merges, self.sheet_data(sheet)?, range))
    }

    pub fn plan_series(
        &self,
        sheet: SheetId,
        request: SeriesRequest,
    ) -> Result<SeriesPlan, EngineError> {
        let range = request.range;
        let columns = request.series_in == SeriesIn::Columns;
        let extent = if columns {
            range.rows()
        } else {
            u32::from(range.cols())
        };
        let auto_fill = request.kind == SeriesType::AutoFill;
        if extent == 1 && request.stop.is_none() && !auto_fill {
            return Err(refused(SeriesRefusal::StopNeeded));
        }
        let seed_cells: Vec<CellPos> = if columns {
            (range.start.col.get()..=range.end.col.get())
                .map(|col| CellPos::new(range.start.row, ColIdx::clamped(i64::from(col))))
                .collect()
        } else {
            let skipped = self.skipped_rows(sheet, range)?;
            (range.start.row.get()..=range.end.row.get())
                .filter(|row| !skipped.contains(row))
                .map(|row| CellPos::new(RowIdx::clamped(i64::from(row)), range.start.col))
                .collect()
        };
        let seeds = seed_cells
            .into_iter()
            .map(|pos| self.seed(sheet, pos, request.kind))
            .collect::<Result<Vec<_>, _>>()?;
        if auto_fill {
            return self.plan_auto_fill(sheet, range, columns, seeds.len());
        }
        self.plan_values(sheet, request, columns, extent == 1, seeds)
    }

    // Builds every value first and writes them as one undo step, so a cancel while building
    // leaves the sheet untouched. `progress` counts the values built.
    pub fn fill_series(
        &mut self,
        sheet: SheetId,
        request: SeriesRequest,
        cancel: &AtomicBool,
        progress: &AtomicU64,
    ) -> Result<SeriesPlan, EngineError> {
        let plan = self.plan_series(sheet, request)?;
        let Some(written) = plan.written else {
            return Ok(plan);
        };
        match &plan.work {
            Work::AutoFill { source, target } => {
                self.extend(sheet, *source, *target, FillMode::Auto)?;
            }
            Work::Values { lines, columns } => {
                let blocks = built_blocks(lines, *columns, written, plan.cells, cancel, progress)?;
                let formats = number_formats(lines, written, plan.cells);
                self.log_content(sheet, written);
                // Formats go first: a cell formatted as text would keep a number as text.
                self.in_fill_group(sheet, written, |book| {
                    book.write_number_formats(sheet, &formats)?;
                    blocks
                        .iter()
                        .try_for_each(|(origin, rows)| book.set_inputs(sheet, *origin, rows))
                })?;
            }
        }
        Ok(plan)
    }

    fn sheet_data(&self, sheet: SheetId) -> Result<&CellStore, EngineError> {
        Ok(&self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?
            .sheet_data)
    }

    // A formula is never replaced by its value, so only AutoFill continues one.
    fn seed(&self, sheet: SheetId, pos: CellPos, kind: SeriesType) -> Result<Seed, EngineError> {
        let input = self.input(sheet, pos);
        let view = self.cell(sheet, pos);
        let auto_fill = kind == SeriesType::AutoFill;
        let refusal = if input.is_empty() && view.kind == ValueKind::Empty {
            Some(SeriesRefusal::SeedEmpty(pos))
        } else if input.starts_with('=') {
            (!auto_fill).then_some(SeriesRefusal::SeedFormula(pos))
        } else if view.kind == ValueKind::Error {
            Some(SeriesRefusal::SeedError {
                cell: pos,
                error: view.text.clone(),
            })
        } else if !auto_fill && view.kind != ValueKind::Number {
            Some(SeriesRefusal::SeedText(pos))
        } else {
            None
        };
        if let Some(refusal) = refusal {
            return Err(refused(refusal));
        }
        Ok(Seed {
            pos,
            value: view.number,
            format: view.style.num_fmt,
        })
    }

    fn plan_values(
        &self,
        sheet: SheetId,
        request: SeriesRequest,
        columns: bool,
        open: bool,
        seeds: Vec<Seed>,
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
        let date_system = self.date_system();
        // Each line is at most one sheet long, so counting it whole before the cap is checked
        // stays bounded, and a single cell that runs off the sheet is told so first.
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
            let mut written = 0u32;
            let mut end = Next::Value;
            for &(from, to) in &visible {
                let mut at = from;
                while at <= to {
                    end = next_value(&progression, written, request.stop)?;
                    if end != Next::Value {
                        break;
                    }
                    written += 1;
                    at += 1;
                }
                if at > from {
                    runs.push(run_of(seed.pos, from, at - 1));
                }
                if end != Next::Value {
                    break;
                }
            }
            if open
                && end == Next::Value
                && next_value(&progression, written, request.stop)? == Next::Value
            {
                return Err(refused(SeriesRefusal::PastSheetEdge));
            }
            cells += u64::from(written);
            if cells > MAX_FILL_CELLS {
                return Err(refused(SeriesRefusal::TooManyCells));
            }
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
                        stopped: end == Next::Stop,
                    });
                }
            }
            lines.push(PlannedLine {
                progression,
                runs,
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

    // AutoFill does what a drag of the fill handle over the selection does, from the cells
    // filled at the start of every row or column, so 1 and 2 continue as 3, 4, 5.
    fn plan_auto_fill(
        &self,
        sheet: SheetId,
        range: Range,
        columns: bool,
        line_count: usize,
    ) -> Result<SeriesPlan, EngineError> {
        let extent = if columns {
            range.rows()
        } else {
            u32::from(range.cols())
        };
        let nothing = SeriesPlan {
            work: Work::Values {
                lines: Vec::new(),
                columns,
            },
            cells: 0,
            occupied: 0,
            written: None,
            reach: None,
        };
        if extent == 1 || line_count == 0 {
            return Ok(nothing);
        }
        let contents = self.contents(sheet)?;
        // Reading the filled start of each line counts against the same cap as writing.
        let mut scanned = 0u64;
        let mut lead = extent;
        let lines = if columns {
            u32::from(range.cols())
        } else {
            range.rows()
        };
        for line in 0..lines {
            let at = |step: u32| {
                if columns {
                    CellPos::new(
                        range.start.row.offset(i64::from(step)),
                        range.start.col.offset(i64::from(line)),
                    )
                } else {
                    CellPos::new(
                        range.start.row.offset(i64::from(line)),
                        range.start.col.offset(i64::from(step)),
                    )
                }
            };
            let filled = (0..lead)
                .take_while(|step| contents(at(*step)).is_filled())
                .count() as u32;
            scanned += u64::from(filled);
            if scanned > MAX_FILL_CELLS {
                return Err(refused(SeriesRefusal::TooManyCells));
            }
            lead = lead.min(filled.max(1));
        }
        if lead >= extent {
            return Ok(nothing);
        }
        let source = if columns {
            Range::new(
                range.start,
                CellPos::new(range.start.row.offset(i64::from(lead) - 1), range.end.col),
            )
        } else {
            Range::new(
                range.start,
                CellPos::new(range.end.row, range.start.col.offset(i64::from(lead) - 1)),
            )
        };
        let rest = if columns {
            Range::new(
                CellPos::new(source.end.row.offset(1), range.start.col),
                range.end,
            )
        } else {
            Range::new(
                CellPos::new(range.start.row, source.end.col.offset(1)),
                range.end,
            )
        };
        let skipped = self.skipped_rows(sheet, rest)?;
        let runs: Vec<Range> = rows_around(rest, &skipped)
            .into_iter()
            .map(|(from, to)| {
                Range::new(
                    CellPos::new(from, rest.start.col),
                    CellPos::new(to, rest.end.col),
                )
            })
            .collect();
        let cells: u64 = runs.iter().map(Range::cell_count).sum();
        if cells > MAX_FILL_CELLS {
            return Err(refused(SeriesRefusal::TooManyCells));
        }
        let merges = self.merged(sheet);
        let sheet_data = self.sheet_data(sheet)?;
        let mut occupied = 0;
        for run in &runs {
            if let Some(refusal) = blocker(&merges, sheet_data, *run) {
                return Err(refused(refusal));
            }
            occupied += content_cells_within(sheet_data, *run).len() as u64;
        }
        let written = bounding(runs.into_iter());
        Ok(SeriesPlan {
            work: Work::AutoFill {
                source,
                target: range,
            },
            cells,
            occupied,
            written,
            reach: written.map(|written| SeriesReach {
                lines: u32::try_from(line_count).unwrap_or(u32::MAX),
                last: written.end,
                stopped: false,
            }),
        })
    }
}

// When the runs fill `written` whole (every line as long as the others, no rows hidden
// between them), the values go in as one block; otherwise run by run.
fn covers_whole(written: Range, cells: u64) -> bool {
    written.cell_count() == cells
}

// Values written from one top-left cell, row by row.
type Block = (CellPos, Vec<Vec<String>>);

fn built_blocks(
    lines: &[PlannedLine],
    columns: bool,
    written: Range,
    cells: u64,
    cancel: &AtomicBool,
    progress: &AtomicU64,
) -> Result<Vec<Block>, EngineError> {
    let mut built = 0u32;
    let mut values: Vec<Vec<Vec<String>>> = Vec::with_capacity(lines.len());
    for line in lines {
        let mut index = 0u32;
        let mut line_values = Vec::with_capacity(line.runs.len());
        for run in &line.runs {
            let length = run.cell_count();
            let mut run_values = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
            for _ in 0..length {
                index += 1;
                built += 1;
                if built.is_multiple_of(CANCEL_CHECK_CELLS) {
                    progress.fetch_add(u64::from(CANCEL_CHECK_CELLS), Ordering::Relaxed);
                    if cancel.load(Ordering::Relaxed) {
                        return Err(EngineError::Cancelled);
                    }
                }
                let value = line.progression.at(index).ok_or_else(|| {
                    EngineError::Rejected(format!("value {index} of the series is not a number"))
                })?;
                run_values.push(value_text(value));
            }
            line_values.push(run_values);
        }
        values.push(line_values);
    }
    progress.fetch_add(u64::from(built % CANCEL_CHECK_CELLS), Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        return Err(EngineError::Cancelled);
    }
    if covers_whole(written, cells) {
        let runs: Vec<Vec<String>> = values.into_iter().flatten().collect();
        let rows = if columns {
            let mut down: Vec<_> = runs.into_iter().map(Vec::into_iter).collect();
            (0..written.rows())
                .map(|_| down.iter_mut().filter_map(Iterator::next).collect())
                .collect()
        } else {
            runs
        };
        return Ok(vec![(written.start, rows)]);
    }
    Ok(lines
        .iter()
        .flat_map(|line| &line.runs)
        .zip(values.into_iter().flatten())
        .map(|(run, run_values)| {
            let rows = if columns {
                run_values.into_iter().map(|value| vec![value]).collect()
            } else {
                vec![run_values]
            };
            (run.start, rows)
        })
        .collect())
}

// A seed's number format goes to its series. A General seed writes none: every styled cell
// costs about 1.5 KB of undo history, and General is what an unstyled cell shows already.
fn number_formats(lines: &[PlannedLine], written: Range, cells: u64) -> Vec<(Range, String)> {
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
