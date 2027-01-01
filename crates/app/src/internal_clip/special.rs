use std::sync::atomic::AtomicBool;

use zenkai_engine::{
    Blanks, Engine, EngineError, Loss, MathPaste, MathPasted, NAMED_CELLS, Operation, Orientation,
    PasteContent, Workbook, past_part, tiled_extent,
};
use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx, SheetId};

use super::{ClipBlock, InternalClip, is_whole_line};
use crate::clipboard::{self, PastedValue};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    All,
    Formulas,
    Values,
    Formats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub content: Content,
    pub orientation: Orientation,
    pub operation: Operation,
    pub blanks: Blanks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    PastSheetEdge,
    TransposeBlocked,
    Merged(Range),
    Shape { rows: u32, cols: u16 },
}

// What a write did: the cells of text it left alone and the areas whose content it decided, or
// the losses that no longer are the ones the user was warned about.
#[derive(Debug, PartialEq, Eq)]
pub enum Written {
    Done {
        text_left: u64,
        wrote: bool,
        settled: Vec<Range>,
    },
    Changed(Vec<Loss>),
}

// The merged cells that decide a paste: those of the sheet copied from and those of the sheet
// pasted into.
#[derive(Clone, Copy)]
pub struct Merges<'a> {
    pub source: &'a [Range],
    pub target: &'a [Range],
}

// What a write is asked to do: the areas, the choice and the losses the user accepted.
#[derive(Clone, Copy)]
struct Paste<'a> {
    targets: &'a [Range],
    choice: Choice,
    approved: &'a [Loss],
}

// One area of a write. `math` holds the copied values as they were before the first area was
// written: an area may cover the copied cells, and Excel uses the copied values for all of them.
struct Run<'a> {
    target: Range,
    choice: Choice,
    math: Option<&'a MathPaste<'a>>,
    approved: &'a [Loss],
}

fn losses_over(
    workbook: &Workbook,
    sheet: SheetId,
    targets: &[Range],
    math: &MathPaste<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<Loss>, EngineError> {
    let mut found = Vec::new();
    if math.operation == Operation::None {
        return Ok(found);
    }
    for target in targets {
        merge_losses(
            &mut found,
            workbook.math_losses(sheet, *target, math, cancel)?,
        );
    }
    Ok(found)
}

// The losses of several areas as one list, the way one area would report them.
fn merge_losses(into: &mut Vec<Loss>, more: Vec<Loss>) {
    for loss in more {
        match into.iter_mut().find(|own| own.result == loss.result) {
            Some(own) => {
                own.count += loss.count;
                let room = NAMED_CELLS.saturating_sub(own.first.len());
                own.first.extend(loss.first.into_iter().take(room));
            }
            None => into.push(loss),
        }
    }
    into.sort_by_key(|loss| loss.result == "0");
}

fn round_up(length: u32, unit: u32) -> u32 {
    length.div_ceil(unit) * unit
}

// The last line a fill reaches along one axis: the used lines, rounded up to whole blocks and
// never past the selection.
fn clipped_end(start: u32, used: u32, unit: u32, selected: u32) -> i64 {
    i64::from(start) + i64::from(round_up(used, unit).min(selected)) - 1
}

fn tile_origins(target: Range, block: (u32, u16)) -> Vec<CellPos> {
    let rows = tiled_extent(target.rows(), block.0);
    let cols = tiled_extent(u32::from(target.cols()), u32::from(block.1));
    (0..rows / block.0)
        .flat_map(|down| {
            (0..cols / u32::from(block.1)).map(move |across| {
                CellPos::new(
                    target.start.row.offset(i64::from(down * block.0)),
                    target
                        .start
                        .col
                        .offset(i64::from(across * u32::from(block.1))),
                )
            })
        })
        .collect()
}

impl InternalClip {
    // Rows and columns the paste covers: the copied block, turned over when transposed.
    pub fn pasted_size(&self, orientation: Orientation) -> (u32, u16) {
        let (rows, cols) = (self.cells.row_count(), self.cells.col_count());
        match orientation {
            Orientation::AsCopied => (rows, cols),
            Orientation::Transposed => (u32::from(cols), u16::try_from(rows).unwrap_or(u16::MAX)),
        }
    }

    // The cells a paste writes, as Excel reads a selection: one cell takes the whole block, a
    // single copied cell fills any selection, and a block fills a selection that holds it a
    // whole number of times. A whole row or column is clipped to the used range. A cut, and
    // whole lines copied over whole lines, are pasted once, from the first cell. `None` when
    // there is nothing to write.
    pub fn special_target(
        &self,
        sheet: SheetId,
        selection: Range,
        used_end: CellPos,
        orientation: Orientation,
        merges: Merges<'_>,
    ) -> Result<Option<Range>, Refusal> {
        let (rows, cols) = self.pasted_size(orientation);
        let origin = selection.start;
        let end_row = i64::from(origin.row.get()) + i64::from(rows) - 1;
        let end_col = i64::from(origin.col.get()) + i64::from(cols) - 1;
        let block = Range::new(
            origin,
            CellPos::new(RowIdx::clamped(end_row), ColIdx::clamped(end_col)),
        );
        let lines_over_lines = is_whole_line(self.range) && is_whole_line(selection);
        let fills = !self.cut && !lines_over_lines && selection.cell_count() > 1;
        let holds_block = selection.rows().is_multiple_of(rows)
            && u32::from(selection.cols()).is_multiple_of(u32::from(cols));
        let target = if !fills {
            if end_row >= i64::from(MAX_ROWS) || end_col >= i64::from(MAX_COLS) {
                return Err(Refusal::PastSheetEdge);
            }
            block
        } else if (rows, cols) == (1, 1) || holds_block {
            if is_whole_line(selection) {
                let Some(used) = selection.clip_to(used_end) else {
                    return Ok(None);
                };
                let end = CellPos::new(
                    RowIdx::clamped(clipped_end(
                        origin.row.get(),
                        used.rows(),
                        rows,
                        selection.rows(),
                    )),
                    ColIdx::clamped(clipped_end(
                        u32::from(origin.col.get()),
                        u32::from(used.cols()),
                        u32::from(cols),
                        u32::from(selection.cols()),
                    )),
                );
                Range::new(origin, end)
            } else {
                selection
            }
        } else {
            return Err(Refusal::Shape { rows, cols });
        };
        if orientation == Orientation::Transposed {
            // The gaps between the copied areas were never copied, so they are not the source.
            let over_the_source = self.sheet == sheet && self.shape.touches(target);
            let over_merged = merges
                .target
                .iter()
                .any(|merged| merged.intersects(&target))
                || merges
                    .source
                    .iter()
                    .any(|merged| merged.intersects(&self.range));
            if over_the_source || over_merged {
                return Err(Refusal::TransposeBlocked);
            }
        } else if let Some(merged) = merges
            .target
            .iter()
            .find(|merged| merged.intersects(&target))
        {
            return Err(Refusal::Merged(*merged));
        }
        Ok(Some(target))
    }

    fn needs_math(&self, targets: &[Range], choice: Choice) -> bool {
        let (rows, cols) = self.pasted_size(choice.orientation);
        let block = u64::from(rows) * u64::from(cols);
        let tiled = targets.iter().map(Range::cell_count).sum::<u64>() > block;
        choice.operation != Operation::None
            || (choice.content == Content::Values && (choice.blanks == Blanks::Skip || tiled))
    }

    // What the paste would lose in `targets`, read before it writes.
    pub fn losses(
        &self,
        workbook: &Workbook,
        sheet: SheetId,
        targets: &[Range],
        choice: Choice,
        cancel: &AtomicBool,
    ) -> Result<Vec<Loss>, EngineError> {
        if choice.operation == Operation::None {
            return Ok(Vec::new());
        }
        let operands = clipboard::operands(workbook, self.sheet, &self.cells);
        let math = self.math_of(&operands, choice);
        losses_over(workbook, sheet, targets, &math, cancel)
    }

    fn math_of<'a>(
        &self,
        operands: &'a [Vec<zenkai_engine::Operand>],
        choice: Choice,
    ) -> MathPaste<'a> {
        MathPaste {
            source: operands,
            orientation: choice.orientation,
            operation: choice.operation,
            blanks: choice.blanks,
        }
    }

    // The whole paste of the dialog, in one undo step, over each of `targets`: the visible
    // runs of a selection that a filter hides rows of. A write that finds other losses than
    // the `approved` ones writes nothing and reports them. A cancel takes back the runs
    // already written before it reports itself.
    pub fn write(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        targets: &[Range],
        choice: Choice,
        approved: &[Loss],
        cancel: &AtomicBool,
    ) -> Result<Written, EngineError> {
        let paste = Paste {
            targets,
            choice,
            approved,
        };
        self.write_runs(workbook, sheet, paste, cancel, |_| {})
    }

    // `after_run` is told how many runs are written, which a test uses to cancel half way.
    fn write_runs(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        paste: Paste<'_>,
        cancel: &AtomicBool,
        mut after_run: impl FnMut(usize),
    ) -> Result<Written, EngineError> {
        let Paste {
            targets,
            choice,
            approved,
        } = paste;
        let operands = self
            .needs_math(targets, choice)
            .then(|| clipboard::operands(workbook, self.sheet, &self.cells));
        let math = operands
            .as_deref()
            .map(|operands| self.math_of(operands, choice));
        let math = math.as_ref();
        if let [only] = targets {
            let run = Run {
                target: *only,
                choice,
                math,
                approved,
            };
            return self.write_area(workbook, sheet, run, cancel);
        }
        let losses = |workbook: &Workbook, targets: &[Range]| match math {
            Some(math) => losses_over(workbook, sheet, targets, math, cancel),
            None => Ok(Vec::new()),
        };
        let found = losses(workbook, targets)?;
        if found != approved {
            return Ok(Written::Changed(found));
        }
        workbook.as_one_undo_step_or_nothing(|workbook| {
            let (mut text_left, mut wrote, mut settled) = (0, false, Vec::new());
            for (index, target) in targets.iter().enumerate() {
                let own = losses(workbook, &[*target])?;
                let run = Run {
                    target: *target,
                    choice,
                    math,
                    approved: &own,
                };
                if let Written::Done {
                    text_left: left,
                    wrote: written,
                    settled: areas,
                } = self.write_area(workbook, sheet, run, cancel)?
                {
                    text_left += left;
                    wrote |= written;
                    settled.extend(areas);
                }
                after_run(index + 1);
            }
            Ok(Written::Done {
                text_left,
                wrote,
                settled,
            })
        })
    }

    fn write_area(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        run: Run<'_>,
        cancel: &AtomicBool,
    ) -> Result<Written, EngineError> {
        let Run {
            target,
            choice,
            math,
            approved,
        } = run;
        let Some(math) = math else {
            let settled = self.paste_special(workbook, sheet, target, choice)?;
            return Ok(Written::Done {
                text_left: 0,
                wrote: true,
                settled,
            });
        };
        let formats = choice.content == Content::All;
        if formats {
            let found = workbook.math_losses(sheet, target, math, cancel)?;
            if found != approved {
                return Ok(Written::Changed(found));
            }
        }
        let write = |workbook: &mut Workbook| -> Result<MathPasted, EngineError> {
            let pasted = workbook.paste_math(sheet, target, math, approved, cancel)?;
            if formats && matches!(pasted, MathPasted::Written { .. }) {
                self.paste_blocks(workbook, sheet, target, PasteContent::Formats, choice)?;
            }
            Ok(pasted)
        };
        let pasted = if formats {
            workbook.as_one_undo_step_or_nothing(write)?
        } else {
            write(workbook)?
        };
        Ok(match pasted {
            MathPasted::Written {
                text_left,
                cells,
                settled,
            } => Written::Done {
                text_left,
                wrote: formats || cells > 0,
                settled,
            },
            MathPasted::Changed(found) => Written::Changed(found),
        })
    }

    // Returns the areas whose content it wrote.
    pub fn paste_special(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        target: Range,
        choice: Choice,
    ) -> Result<Vec<Range>, EngineError> {
        if self.cut {
            return self.paste(workbook, sheet, target.start);
        }
        let content = match choice.content {
            Content::Values => {
                let mut written =
                    self.paste_values(workbook, sheet, target.start, choice.orientation)?;
                written.push(target);
                return Ok(written);
            }
            Content::All => PasteContent::All,
            Content::Formulas => PasteContent::Formulas,
            Content::Formats => PasteContent::Formats,
        };
        self.paste_blocks(workbook, sheet, target, content, choice)
    }

    fn paste_blocks(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        target: Range,
        content: PasteContent,
        choice: Choice,
    ) -> Result<Vec<Range>, EngineError> {
        let orientation = choice.orientation;
        let paste_block = |workbook: &mut Workbook, block: &ClipBlock, at: CellPos, area: Range| {
            let (row_offset, col_offset) = match orientation {
                Orientation::AsCopied => (block.row_offset, u32::from(block.col_offset)),
                Orientation::Transposed => (u32::from(block.col_offset), block.row_offset),
            };
            let place = CellPos::new(
                at.row.offset(i64::from(row_offset)),
                at.col.offset(i64::from(col_offset)),
            );
            let area = if self.blocks.len() == 1 {
                area
            } else {
                Range::single(place)
            };
            workbook.paste_special(
                sheet,
                area,
                &block.copied,
                content,
                orientation,
                choice.blanks,
            )
        };
        match self.blocks.as_slice() {
            [only] => paste_block(workbook, only, target.start, target),
            blocks => workbook.as_one_undo_step_or_nothing(|workbook| {
                let mut written = Vec::new();
                for at in tile_origins(target, self.pasted_size(orientation)) {
                    for block in blocks {
                        written.extend(paste_block(workbook, block, at, target)?);
                    }
                }
                Ok(written)
            }),
        }
    }

    // The values shown in the copied cells, with no formula and no format, as Paste Values.
    // Returns the areas it cleared past them: the rest of whole lines, which is blank.
    pub fn paste_values(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        origin: CellPos,
        orientation: Orientation,
    ) -> Result<Vec<Range>, EngineError> {
        let rows = clipboard::cell_values(workbook, self.sheet, &self.cells);
        let rows = match orientation {
            Orientation::AsCopied => rows,
            Orientation::Transposed => transposed(&rows),
        };
        let blank = self.rest_of_lines(origin, orientation);
        if blank.is_empty() {
            clipboard::enter_values(workbook, sheet, origin, rows)?;
            return Ok(blank);
        }
        blank
            .iter()
            .try_for_each(|range| workbook.check_paste_rows(sheet, *range))?;
        workbook.as_one_undo_step_or_nothing(|workbook| {
            clipboard::enter_values(workbook, sheet, origin, rows)?;
            blank
                .iter()
                .try_for_each(|range| workbook.clear(sheet, *range))
        })?;
        Ok(blank)
    }

    // Where the cells of whole lines past the values land from `origin`; nowhere if the lines do
    // not fit from there.
    fn rest_of_lines(&self, origin: CellPos, orientation: Orientation) -> Vec<Range> {
        if !is_whole_line(self.range) {
            return Vec::new();
        }
        let (rows, cols) = self.pasted_extent();
        let whole = (rows, u32::from(cols));
        let held = (self.cells.row_count(), u32::from(self.cells.col_count()));
        let turned = |(rows, cols): (u32, u32)| match orientation {
            Orientation::AsCopied => (rows, cols),
            Orientation::Transposed => (cols, rows),
        };
        let ((rows, cols), (held_rows, held_cols)) = (turned(whole), turned(held));
        let fits = origin.row.get() + rows <= MAX_ROWS
            && u32::from(origin.col.get()) + cols <= u32::from(MAX_COLS);
        if !fits {
            return Vec::new();
        }
        let end = CellPos::new(
            origin.row.offset(i64::from(rows) - 1),
            origin.col.offset(i64::from(cols) - 1),
        );
        past_part(Range::new(origin, end), held_rows, held_cols)
    }
}

fn transposed(rows: &[Vec<PastedValue>]) -> Vec<Vec<PastedValue>> {
    let width = rows.first().map_or(0, Vec::len);
    let mut columns: Vec<_> = rows.iter().map(|row| row.iter()).collect();
    (0..width)
        .map(|_| {
            columns
                .iter_mut()
                .filter_map(Iterator::next)
                .cloned()
                .collect()
        })
        .collect()
}
