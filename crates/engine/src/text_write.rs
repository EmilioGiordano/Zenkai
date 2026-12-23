// Text to Columns, writing: the inputs of every written rectangle, worked out before the
// first one is written.

use std::sync::atomic::AtomicBool;

use ironcalc::base::number_format::get_num_fmt_str;
use ironcalc::base::types::Worksheet;
use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::filtered_clear::row_styles;
use crate::range_set::RangeSet;
use crate::rectangles::covering_rectangles;
use crate::text_convert::{CellFormatting, CellInput, TargetFormat, cell_input};
use crate::text_source::{SourceRows, offset_of, unless_cancelled};
use crate::text_to_columns::{SplitPlan, TextToColumns, kept_pieces};
use crate::workbook::{Workbook, area, col_i32, paste_run, rejected, row_i32};
use crate::yearless_date::DAY_MONTH_FORMAT;

pub(crate) struct BlockWrite {
    origin: CellPos,
    rows: Vec<Vec<String>>,
    // Cells that take Excel's d-mmm before their day and month is written.
    day_months: Vec<Range>,
}

impl BlockWrite {
    pub(crate) fn range(&self) -> Range {
        let height = i64::try_from(self.rows.len()).unwrap_or(i64::MAX);
        let width = self.rows.first().map_or(0, Vec::len);
        let width = i64::try_from(width).unwrap_or(i64::MAX);
        Range::new(
            self.origin,
            CellPos::new(
                self.origin.row.offset(height - 1),
                self.origin.col.offset(width - 1),
            ),
        )
    }
}

impl Workbook {
    pub(crate) fn block_writes(
        &self,
        sheet: SheetId,
        job: &TextToColumns,
        rows: &SourceRows,
        plan: &SplitPlan,
        cancel: &AtomicBool,
    ) -> Result<Vec<BlockWrite>, EngineError> {
        let ws = worksheet(self.model.get_model(), sheet)?;
        let targets = TargetFormats::of(self, ws, plan.block);
        let spaces = job.split.spaces();
        let days = self.date_system();
        let kept = kept_pieces(job, rows.widest);
        let mut writes = Vec::new();
        for row_run in rows.rows.chunk_by(|a, b| b.row.get() == a.row.get() + 1) {
            let row_offset = offset_of(row_run[0].row, rows.source.start.row);
            let origin = CellPos::new(
                plan.block.start.row.offset(row_offset),
                plan.block.start.col,
            );
            let mut day_months = Vec::new();
            let inputs = row_run
                .iter()
                .enumerate()
                .map(|(index, source_row)| {
                    unless_cancelled(cancel)?;
                    let row = origin.row.offset(index as i64);
                    Ok(kept
                        .iter()
                        .enumerate()
                        .filter_map(|(packed, piece)| {
                            let text = source_row.pieces.get(*piece).map_or("", String::as_str);
                            let pos = CellPos::new(row, plan.block.start.col.offset(packed as i64));
                            let target = targets.at(ws, pos);
                            let format = job.format(*piece);
                            let CellInput { text, formatting } = cell_input(
                                text, format, job.marks, job.dates, spaces, days, target,
                            )?;
                            if formatting == CellFormatting::DayMonth {
                                day_months.push(pos);
                            }
                            Some(text)
                        })
                        .collect())
                })
                .collect::<Result<Vec<Vec<String>>, EngineError>>()?;
            writes.push(BlockWrite {
                origin,
                rows: inputs,
                day_months: covering_rectangles(day_months),
            });
        }
        unless_cancelled(cancel)?;
        Ok(writes)
    }

    // No input is a formula: text that starts like one is quoted or lands in a Text cell, so
    // the formula limits do not apply. The plan refused whatever the engine would refuse here.
    pub(crate) fn write_blocks(
        &mut self,
        sheet: SheetId,
        block: Range,
        writes: &[BlockWrite],
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<(), EngineError> {
        let written = RangeSet::of(writes.iter().map(BlockWrite::range));
        self.forget_ignores(sheet, &written);
        self.log_bookkeeping(sheet, block);
        let depth = self.model.undo_depth();
        let result = self.as_one_undo_step(|book| {
            // The step evaluates once when it ends, not once per rectangle.
            book.model.pause_evaluation();
            book.model.write_within(sheet, block, |model| {
                writes.iter().try_for_each(|write| {
                    if cancelled() {
                        return Err(EngineError::Cancelled);
                    }
                    // The engine keeps a date format a cell already has when a date is written.
                    write.day_months.iter().try_for_each(|cells| {
                        model
                            .update_range_style(&area(sheet, *cells), "num_fmt", DAY_MONTH_FORMAT)
                            .map_err(rejected)
                    })?;
                    paste_run(model, sheet, write.origin, &write.rows)
                })?;
                if cancelled() {
                    return Err(EngineError::Cancelled);
                }
                Ok(())
            })
        });
        if result.is_err() {
            self.take_back_past(depth)?;
        }
        result
    }
}

// The format of each cell of the block, read as `Worksheet::get_style` does but
// with the row and column styles looked up once, not once per cell.
pub(crate) struct TargetFormats {
    style_formats: Vec<TargetFormat>,
    row_styles: std::collections::HashMap<i32, Option<i32>>,
    first_col: i32,
    column_styles: Vec<i32>,
}

impl TargetFormats {
    pub(crate) fn of(book: &Workbook, ws: &Worksheet, block: Range) -> TargetFormats {
        let styles = &book.model.get_model().workbook.styles;
        let style_formats = styles
            .cell_xfs
            .iter()
            .map(|xf| TargetFormat::of_code(get_num_fmt_str(xf.num_fmt_id, &styles.num_fmts)))
            .collect();
        let first_col = col_i32(block.start.col);
        let column_styles = (first_col..=col_i32(block.end.col))
            .map(|col| {
                ws.cols
                    .iter()
                    .find(|range| (range.min..=range.max).contains(&col))
                    .and_then(|range| range.style)
                    .unwrap_or(0)
            })
            .collect();
        TargetFormats {
            style_formats,
            row_styles: row_styles(ws),
            first_col,
            column_styles,
        }
    }

    pub(crate) fn at(&self, ws: &Worksheet, pos: CellPos) -> TargetFormat {
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let style = match ws.sheet_data.get(row, col) {
            Some(cell) => cell.get_style(),
            None => match self.row_styles.get(&row) {
                Some(Some(style)) => *style,
                _ => self
                    .column_styles
                    .get((col - self.first_col) as usize)
                    .copied()
                    .unwrap_or(0),
            },
        };
        usize::try_from(style)
            .ok()
            .and_then(|index| self.style_formats.get(index))
            .copied()
            .unwrap_or(TargetFormat::Other)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::atomic::AtomicU32;

    use ironcalc::base::{Model, UserModel};

    use super::*;
    use crate::date_system::DateSystem;
    use crate::saved::SavedSlot;
    use crate::sheet_settings::Carried;
    use crate::text_convert::{ColumnFormat, ImportDateOrder};
    use crate::undo_limit::tests::{assert_history_whole, fill_history};
    use crate::workbook::{Engine, evaluated_user_model};
    use crate::yearless_date::ENGLISH_2026;

    const SHEET: SheetId = SheetId(0);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    // Rows 1 and 3 split into two rectangles; B1, B2 and B3 hold numbers stored as text whose
    // errors are ignored, the first and second in the file.
    fn two_rectangles() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (at, text) in [
            ("A1", "a	b"),
            ("A3", "c	d"),
            ("B1", "'5"),
            ("B2", "'6"),
            ("B3", "'7"),
            ("D1", "=A1&B1"),
        ] {
            book.set_input(SHEET, pos(at), text).unwrap();
        }
        book.ignore_number_text(SHEET, &[pos("B1"), pos("B2")], true)
            .unwrap();
        book.ignore_number_text(SHEET, &[pos("B3")], false).unwrap();
        book.set_input(SHEET, pos("E9"), "last edit").unwrap();
        book
    }

    fn planned(book: &Workbook, source: &str) -> (Range, Vec<BlockWrite>) {
        let job = TextToColumns::new(Range::parse_a1(source).unwrap(), ENGLISH_2026);
        let cancel = AtomicBool::new(false);
        let rows = book
            .split_source(SHEET, &job, &cancel, &AtomicU32::new(0))
            .unwrap();
        let plan = book
            .checked_plan(
                SHEET,
                &job,
                &rows,
                &cancel,
                crate::workbook::MAX_STYLED_CELLS,
            )
            .unwrap();
        let writes = book
            .block_writes(SHEET, &job, &rows, &plan, &cancel)
            .unwrap();
        (plan.block, writes)
    }

    fn ignored(book: &Workbook) -> [bool; 3] {
        ["B1", "B2", "B3"].map(|at| book.number_text_ignored(SHEET, pos(at)))
    }

    fn cells(book: &Workbook) -> Vec<String> {
        book.filled_cells(SHEET)
            .into_iter()
            .map(|at| format!("{at}|{}|{:?}", book.input(SHEET, at), book.cell(SHEET, at)))
            .collect()
    }

    #[test]
    fn a_date_before_1904_stays_its_text_in_a_1904_workbook() {
        let mut model = Model::new_empty("Book1", "en", "UTC", "en").unwrap();
        model.workbook.settings.date_system = DateSystem::Date1904.into();
        let mut book = evaluated_user_model(
            UserModel::from_model(model),
            Carried::default(),
            SavedSlot::default(),
            Vec::new(),
        );
        book.set_input(SHEET, pos("A1"), "'31/12/1903\t2/1/1904")
            .unwrap();
        let mut job = TextToColumns::new(Range::parse_a1("A1").unwrap(), ENGLISH_2026);
        job.formats = vec![ColumnFormat::Date(ImportDateOrder::Dmy); 2];
        let (cancel, rows_read) = (AtomicBool::new(false), AtomicU32::new(0));
        let done = book
            .text_to_columns(SHEET, &job, &cancel, &rows_read)
            .unwrap();
        assert_eq!(done.plan.date_unparsed, 1);
        assert_eq!(book.cell(SHEET, pos("A1")).text, "31/12/1903");
        assert_eq!(book.cell(SHEET, pos("B1")).number, Some(1.0));
    }

    #[test]
    fn only_the_written_rows_lose_their_ignored_errors() {
        let mut book = two_rectangles();
        let (block, writes) = planned(&book, "A1:A3");
        book.write_blocks(SHEET, block, &writes, || false).unwrap();
        assert_eq!(ignored(&book), [false, true, false]);
        book.undo().unwrap();
        assert_eq!(ignored(&book), [true, true, true]);
    }

    #[test]
    fn a_cancel_after_the_first_rectangle_takes_the_write_back_whole() {
        let mut book = two_rectangles();
        let (block, writes) = planned(&book, "A1:A3");
        assert_eq!(writes.len(), 2);
        let before = cells(&book);
        let depth = book.model.undo_depth();
        let id = book.sheet_key(SHEET).unwrap();
        let in_file = book.ignored.sqref_for(id);
        let mut polls = 0;
        let cancelled = book.write_blocks(SHEET, block, &writes, || {
            polls += 1;
            polls == 2
        });
        assert!(matches!(cancelled, Err(EngineError::Cancelled)));
        assert_eq!(polls, 2);
        let unchanged = |book: &Workbook| {
            assert_eq!(cells(book), before);
            assert_eq!(book.model.undo_depth(), depth);
            assert!(!book.model.can_redo());
            assert_eq!(ignored(book), [true, true, true]);
            assert_eq!(book.ignored.sqref_for(id), in_file);
            assert!(!book.model.is_evaluation_paused());
            assert!(!book.model.is_edit_group_open());
        };
        unchanged(&book);
        book.redo().unwrap();
        unchanged(&book);
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, pos("E9")), "");
        assert_eq!(book.input(SHEET, pos("A1")), "a	b");
        book.redo().unwrap();
        unchanged(&book);
    }

    #[test]
    fn a_cancelled_write_keeps_every_older_step() {
        let mut book = two_rectangles();
        fill_history(&mut book);
        let (block, writes) = planned(&book, "A1:A3");
        let mut polls = 0;
        let cancelled = book.write_blocks(SHEET, block, &writes, || {
            polls += 1;
            polls == 2
        });
        assert!(matches!(cancelled, Err(EngineError::Cancelled)));
        assert_history_whole(&mut book);
    }

    #[test]
    fn a_cancel_during_the_only_rectangle_takes_it_back() {
        let mut book = two_rectangles();
        let (block, writes) = planned(&book, "A1");
        assert_eq!(writes.len(), 1);
        let before = cells(&book);
        let depth = book.model.undo_depth();
        let mut polls = 0;
        let cancelled = book.write_blocks(SHEET, block, &writes, || {
            polls += 1;
            polls == 2
        });
        assert!(matches!(cancelled, Err(EngineError::Cancelled)));
        assert_eq!(cells(&book), before);
        assert_eq!(book.model.undo_depth(), depth);
        assert!(!book.model.can_redo());
        assert_eq!(ignored(&book), [true, true, true]);
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, pos("E9")), "");
    }

    #[test]
    fn a_cancel_before_the_first_rectangle_leaves_the_history_alone() {
        let mut book = two_rectangles();
        book.undo().unwrap();
        let (block, writes) = planned(&book, "A1:A3");
        let before = cells(&book);
        let cancelled = book.write_blocks(SHEET, block, &writes, || true);
        assert!(matches!(cancelled, Err(EngineError::Cancelled)));
        assert_eq!(cells(&book), before);
        assert_eq!(ignored(&book), [true, true, true]);
        book.redo().unwrap();
        assert_eq!(book.input(SHEET, pos("E9")), "last edit");
    }
}
