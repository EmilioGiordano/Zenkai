use ironcalc::base::cf_types::CfRule;
use ironcalc::base::{ClipboardData, UserModel};
use serde_json::Value;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::cell_moves::CellMove;
use crate::error::EngineError;
use crate::paste_special::{Orientation, PasteContent};
use crate::workbook::{
    Copied, Engine, Painter, Workbook, area, col_i32, is_whole_lines, paint_error, rejected,
    row_i32, select,
};

type Corners = (i32, i32, i32, i32);

// The most blank cells a paste gives their formats to; a larger one does it up to the used area.
const MAX_PAINTED_BLANKS: u64 = 1_000_000;

pub(crate) fn corners(range: Range) -> Corners {
    let (start, end) = (range.start, range.end);
    (
        row_i32(start.row),
        col_i32(start.col),
        row_i32(end.row),
        col_i32(end.col),
    )
}

// What `target` has past its first `rows` and `cols`.
pub fn past_part(target: Range, rows: u32, cols: u32) -> Vec<Range> {
    let start = target.start;
    let mut past = Vec::new();
    if u32::from(target.cols()) > cols {
        let last = target.end.row.min(start.row.offset(i64::from(rows) - 1));
        past.push(Range::new(
            CellPos::new(start.row, start.col.offset(i64::from(cols))),
            CellPos::new(last, target.end.col),
        ));
    }
    if target.rows() > rows {
        past.push(Range::new(
            CellPos::new(start.row.offset(i64::from(rows)), start.col),
            target.end,
        ));
    }
    past
}

// Who gives the formats of the blank cells of a block: a paste of many tiles does it once for all.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlankPaint {
    WithTheBlock,
    AfterAllTiles,
}

// A paste with more formats than one paint takes still brings its cells, which have their own.
fn without_formats(error: EngineError) -> Result<(), EngineError> {
    match error {
        EngineError::PaintTooManyCells | EngineError::PaintPatternNotSupported => {
            tracing::warn!(%error, "the blank cells of a paste keep the formats they had");
            Ok(())
        }
        error => Err(error),
    }
}

fn rows_i32(range: Range) -> i32 {
    row_i32(range.end.row) - row_i32(range.start.row) + 1
}

fn cols_i32(range: Range) -> i32 {
    col_i32(range.end.col) - col_i32(range.start.col) + 1
}

impl Copied {
    fn field(&self, name: &str) -> Result<Value, EngineError> {
        self.payload
            .get(name)
            .cloned()
            .ok_or_else(|| rejected(format!("clipboard payload lacks {name}")))
    }

    fn sheet(&self) -> Result<SheetId, EngineError> {
        serde_json::from_value(self.field("sheet")?)
            .map(SheetId)
            .map_err(rejected)
    }

    // The part of `range` the payload holds.
    pub(crate) fn held(&self) -> Result<Range, EngineError> {
        let (first_row, first_col, last_row, last_col): Corners =
            serde_json::from_value(self.field("range")?).map_err(rejected)?;
        let corner = |row: i32, col: i32| {
            CellPos::new(
                RowIdx::clamped(i64::from(row) - 1),
                ColIdx::clamped(i64::from(col) - 1),
            )
        };
        Ok(Range::new(
            corner(first_row, first_col),
            corner(last_row, last_col),
        ))
    }
}

impl Workbook {
    // Gives `target`, filled with repetitions of `copied`, the formats of its blank cells that the
    // payload does not hold. Those of whole lines come with `paint_lines`.
    pub(crate) fn paint_blanks(
        &mut self,
        sheet: SheetId,
        target: Range,
        copied: &Copied,
        content: PasteContent,
        orientation: Orientation,
    ) -> Result<(), EngineError> {
        let Some(formats) = copied.blank_formats.as_ref() else {
            return Ok(());
        };
        let held = copied.held()?;
        let (held_rows, held_cols) = (rows_i32(held), cols_i32(held));
        let (rows, cols) = (rows_i32(copied.range), cols_i32(copied.range));
        let painted = if target.cell_count() <= MAX_PAINTED_BLANKS {
            Some(target)
        } else {
            target.clip_to(self.used_end(sheet))
        };
        let Some(target) = painted else {
            return Ok(());
        };
        let transposed = orientation == Orientation::Transposed;
        let styles = formats.styles(transposed);
        let keeps_quotes = content == PasteContent::Formats;
        let painted = self.model.write_removing_within(sheet, target, |model| {
            model.paint_styles(
                &area(sheet, target),
                &styles,
                keeps_quotes,
                |down, across| {
                    let (down, across) = if transposed {
                        (across, down)
                    } else {
                        (down, across)
                    };
                    let (down, across) = (down % rows, across % cols);
                    (down >= held_rows || across >= held_cols).then(|| formats.at(down, across))
                },
            )
        });
        match painted.map_err(paint_error) {
            Ok(Some(_)) => {
                self.model.count_number_format_edit();
                self.model.count_style_edit();
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => without_formats(error),
        }
    }

    // Gives `target` the formats of the whole lines `copied`, before their cells land, which bring
    // their own. Lines with more formats than a paint takes land with those of their cells only.
    pub(crate) fn paint_lines(
        &mut self,
        sheet: SheetId,
        target: Range,
        copied: &Copied,
        content: PasteContent,
    ) -> Result<(), EngineError> {
        let paint: Painter = if content == PasteContent::Formats {
            UserModel::paint_format_keeping_quotes
        } else {
            UserModel::paint_format
        };
        self.paint_area((copied.sheet()?, copied.range), (sheet, target), paint)
            .map_or_else(without_formats, |_| Ok(()))
    }

    // Pastes the copied cells as the block `source`, which starts where they do. What the block
    // has past the cells the payload holds is blank, and it lands as blank cells do.
    pub(crate) fn paste_block(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        copied: &Copied,
        source: Range,
        blank_formats: BlankPaint,
        cut: bool,
    ) -> Result<(), EngineError> {
        let data: ClipboardData =
            serde_json::from_value(copied.field("data")?).map_err(rejected)?;
        let SheetId(source_sheet) = copied.sheet()?;
        let conditional_formats: Vec<(String, CfRule)> =
            serde_json::from_value(copied.field("conditional_formats")?).map_err(rejected)?;
        let held = copied.held()?;
        let target = Range::new(
            at,
            CellPos::new(
                at.row.offset(i64::from(source.rows()) - 1),
                at.col.offset(i64::from(source.cols()) - 1),
            ),
        );
        if cut && (target.rows(), target.cols()) != (source.rows(), source.cols()) {
            return Err(EngineError::PastSheetEdge);
        }
        self.check_paste_rows(sheet, target)?;
        let blank = past_part(target, held.rows(), u32::from(held.cols()));
        let paints = blank_formats == BlankPaint::WithTheBlock && !blank.is_empty();
        self.model
            .edit_keeping_cells(|model| select(model, sheet, Range::single(at)))?;
        self.log_content(sheet, target);
        if cut {
            self.log_content(SheetId(source_sheet), source);
        }
        let cuts_lines = cut && is_whole_lines(source);
        let brings_rules = !conditional_formats.is_empty();
        let write = |model: &mut UserModel<'static>| {
            if cut {
                return model.paste_cut_area(source_sheet, corners(held), &data, corners(source));
            }
            model.paste_from_clipboard_with_conditional_formats(
                source_sheet,
                corners(held),
                &data,
                &conditional_formats,
                false,
            )
        };
        let paste = |book: &mut Workbook| -> Result<(), EngineError> {
            // A cut moves the formats of its whole lines itself.
            if paints && !cut && is_whole_lines(source) {
                book.paint_lines(sheet, target, copied, PasteContent::All)?;
            }
            let pasted = if cut {
                write(&mut book.model)
            } else {
                book.model.write_within(sheet, target, write)
            };
            pasted.map_err(rejected)?;
            // After the paste: a cut can land over the cells it takes.
            for range in &blank {
                book.clear_contents(sheet, *range)?;
            }
            if paints {
                book.paint_blanks(
                    sheet,
                    target,
                    copied,
                    PasteContent::All,
                    Orientation::AsCopied,
                )?;
            }
            if copied.styled {
                book.model.count_copy_edit();
            }
            // The formats and sizes of whole lines, and the rules over the cells, came too.
            if cuts_lines || brings_rules {
                book.model.count_style_edit();
            }
            // Other cells' formulas that pointed into the cut range were rewritten too,
            // and none of them is logged.
            if cut {
                book.model.record_unknown();
                book.log_move(SheetId(source_sheet), CellMove::Mixed(source));
                book.log_overwritten(sheet, [target]);
                book.log_move(sheet, CellMove::Cut);
            }
            Ok(())
        };
        let paste = |book: &mut Workbook| {
            if blank.is_empty() {
                paste(book)
            } else {
                book.as_one_undo_step_or_nothing(paste)
            }
        };
        let pasted = if cut {
            self.naming_cut_headers((SheetId(source_sheet), source), (sheet, target), paste)
        } else {
            self.naming_headers(sheet, &[target], paste)
        };
        self.settled(pasted)
    }
}
