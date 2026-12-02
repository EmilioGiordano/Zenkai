use zenkai_types::{CellPos, Range, SheetId};

use super::{SeriesPlan, SeriesReach, Work, blocker, bounding, refused};
use crate::auto_filter::rows_around;
use crate::error::EngineError;
use crate::model::content_cells_within;
use crate::series::SeriesRefusal;
use crate::watch::Watch;
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};

impl Workbook {
    // AutoFill does what a drag of the fill handle over the selection does, from the cells
    // filled at the start of every row or column, so 1 and 2 continue as 3, 4, 5.
    pub(super) fn plan_auto_fill(
        &self,
        sheet: SheetId,
        range: Range,
        columns: bool,
        line_count: usize,
        watch: &mut Watch,
    ) -> Result<SeriesPlan, EngineError> {
        let extent = if columns {
            range.rows()
        } else {
            u32::from(range.cols())
        };
        if extent == 1 || line_count == 0 {
            return Ok(SeriesPlan::nothing());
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
            watch.tick(u64::from(filled))?;
            lead = lead.min(filled.max(1));
        }
        if lead >= extent {
            return Ok(SeriesPlan::nothing());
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
        watch.flush()?;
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
