use ironcalc::base::cf_types::CfRule;
use ironcalc::base::types::Style;
use ironcalc::base::{ClipboardData, UserModel};
use serde_json::Value;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::cell_moves::CellMove;
use crate::error::EngineError;
use crate::model::{for_each_within, position};
use crate::paste_special::PasteContent;
use crate::rectangles::covering_rectangles;
use crate::workbook::{
    Copied, Engine, MAX_STYLED_CELLS, Workbook, area, col_i32, is_whole_lines, rejected, row_i32,
    select,
};

type Corners = (i32, i32, i32, i32);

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
pub(crate) fn past_part(target: Range, rows: u32, cols: u32) -> Vec<Range> {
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

impl Copied {
    fn field(&self, name: &str) -> Result<Value, EngineError> {
        self.payload
            .get(name)
            .cloned()
            .ok_or_else(|| rejected(format!("clipboard payload lacks {name}")))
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
    // Blank cells with no format, pasted over `range` inside the used area.
    pub(crate) fn land_blank(
        &mut self,
        sheet: SheetId,
        range: Range,
        content: PasteContent,
    ) -> Result<(), EngineError> {
        match content {
            PasteContent::All => {
                self.clear_contents(sheet, range)?;
                for formatted in self.formatted_rectangles(sheet, range)? {
                    self.model
                        .range_clear_formatting(&area(sheet, formatted))
                        .map_err(rejected)?;
                }
            }
            PasteContent::Formulas => return self.clear_contents(sheet, range),
            PasteContent::Formats => {
                for formatted in self.formatted_rectangles(sheet, range)? {
                    self.leave_only_quotes(sheet, formatted)?;
                }
            }
        }
        self.model.count_number_format_edit();
        self.model.count_style_edit();
        Ok(())
    }

    // Only the cells that have a format of their own, so the work does not follow the size of the
    // range.
    fn formatted_rectangles(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<Vec<Range>, EngineError> {
        let worksheet = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let mut formatted = Vec::new();
        for_each_within(&worksheet.sheet_data, range, |row, col, cell| {
            if cell.get_style() != 0 {
                formatted.push(position(row, col));
            }
        });
        if formatted.len() as u64 > MAX_STYLED_CELLS {
            return Err(EngineError::StyleTooManyCells);
        }
        Ok(covering_rectangles(formatted))
    }

    // The quote of a text is a format, but it is part of what the cell holds.
    fn leave_only_quotes(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError> {
        let model = self.model.get_model();
        let styles = (row_i32(range.start.row)..=row_i32(range.end.row))
            .map(|row| {
                (col_i32(range.start.col)..=col_i32(range.end.col))
                    .map(|col| {
                        let own = model.get_style_for_cell(sheet.0, row, col)?;
                        Ok(Style {
                            quote_prefix: own.quote_prefix,
                            ..Style::default()
                        })
                    })
                    .collect()
            })
            .collect::<Result<Vec<Vec<Style>>, String>>()
            .map_err(rejected)?;
        select(&mut self.model, sheet, range)?;
        self.model
            .write_within(sheet, range, |model| model.on_paste_styles(&styles))
            .map_err(rejected)
    }

    // Pastes the copied cells as the block `source`, which starts where they do. What the block
    // has past the cells the payload holds is blank, and it lands as blank cells do. A paste of
    // many tiles gives the `used_end` the sheet had before the first one: reading it again after
    // each of them would walk the whole sheet.
    pub(crate) fn paste_block(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        copied: &Copied,
        source: Range,
        used_end: Option<CellPos>,
        cut: bool,
    ) -> Result<(), EngineError> {
        let data: ClipboardData =
            serde_json::from_value(copied.field("data")?).map_err(rejected)?;
        let source_sheet: u32 = serde_json::from_value(copied.field("sheet")?).map_err(rejected)?;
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
        let blank: Vec<Range> = past_part(target, held.rows(), u32::from(held.cols()))
            .into_iter()
            .filter_map(|range| range.clip_to(used_end.unwrap_or_else(|| self.used_end(sheet))))
            .collect();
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
            let pasted = if cut {
                write(&mut book.model)
            } else {
                book.model.write_within(sheet, target, write)
            };
            pasted.map_err(rejected)?;
            // After the paste: a cut can land over the cells it takes.
            for range in &blank {
                book.land_blank(sheet, *range, PasteContent::All)?;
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
