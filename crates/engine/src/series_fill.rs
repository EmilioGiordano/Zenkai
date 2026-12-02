mod auto_fill;
mod blocks;
mod plan;

use std::sync::atomic::{AtomicBool, AtomicU64};

use ironcalc::base::cell_store::CellStore;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ValueKind};

use crate::error::EngineError;
use crate::fill::FillMode;
use crate::inputs_plan::array_split_by;
use crate::series::{SeriesIn, SeriesRefusal, SeriesRequest, SeriesType};
use crate::watch::Watch;
use crate::workbook::{Engine, Workbook};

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

    fn nothing() -> SeriesPlan {
        SeriesPlan {
            work: Work::Values {
                lines: Vec::new(),
                columns: true,
            },
            cells: 0,
            occupied: 0,
            written: None,
            reach: None,
        }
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

// The values of one row or column, in the order of its runs; rows a filter hides lie
// between runs. Planning computes them, so writing cannot meet a value it refused.
#[derive(Clone, Debug)]
struct PlannedLine {
    runs: Vec<Range>,
    values: Vec<f64>,
    format: String,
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

    // Read only; `cancel` stops it between cells with `EngineError::Cancelled`.
    pub fn plan_series(
        &self,
        sheet: SheetId,
        request: SeriesRequest,
        cancel: &AtomicBool,
    ) -> Result<SeriesPlan, EngineError> {
        let mut watch = Watch::cancel_only(cancel);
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
            .map(|pos| {
                watch.tick(1)?;
                self.seed(sheet, pos, request.kind)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if auto_fill {
            return self.plan_auto_fill(sheet, range, columns, seeds.len(), &mut watch);
        }
        self.plan_values(sheet, request, columns, extent == 1, seeds, &mut watch)
    }

    // Plans, then builds every value before writing them as one undo step, so a cancel
    // leaves the sheet untouched. `progress` counts the cells built.
    pub fn fill_series(
        &mut self,
        sheet: SheetId,
        request: SeriesRequest,
        cancel: &AtomicBool,
        progress: &AtomicU64,
    ) -> Result<SeriesPlan, EngineError> {
        let plan = self.plan_series(sheet, request, cancel)?;
        let Some(written) = plan.written else {
            return Ok(plan);
        };
        let mut watch = Watch::new(cancel, progress);
        match &plan.work {
            Work::AutoFill { source, target } => {
                self.extend_watched(sheet, *source, *target, FillMode::Auto, &mut watch)?;
            }
            Work::Values { lines, columns } => {
                let blocks = blocks::built(lines, *columns, written, plan.cells, &mut watch)?;
                let formats = blocks::number_formats(lines, written, plan.cells);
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
}
