// Copies of one formula over a range, stored as one formula that every cell shares.

use ironcalc::base::expressions::types::CellReferenceIndex;
use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::text_convert::TargetFormat;
use crate::text_write::TargetFormats;
use crate::workbook::{Engine, Workbook, area, check_input, col_i32, rejected, row_i32};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilledFormat {
    // Each cell keeps its own.
    OfEachCell,
    // The whole format of the cell the line is filled from.
    OfSource,
}

// The cells of `range` but its first, as the rest of the first row and the rows below it.
fn past_the_first(range: Range) -> impl Iterator<Item = Range> {
    let Range { start, end } = range;
    let beside = (range.cols() > 1).then(|| {
        Range::new(
            CellPos::new(start.row, start.col.offset(1)),
            CellPos::new(start.row, end.col),
        )
    });
    let below =
        (range.rows() > 1).then(|| Range::new(CellPos::new(start.row.offset(1), start.col), end));
    beside.into_iter().chain(below)
}

impl Workbook {
    // What typing `text` in `from` gives in `to`, its references shifted. The typed text is
    // extended, not the cell it would produce, so a date, a percent or quoted text fills as
    // typed, as in Excel.
    pub(crate) fn copied_text(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        to: CellPos,
    ) -> Result<String, EngineError> {
        let at = |pos: CellPos| CellReferenceIndex {
            sheet: sheet.0,
            row: row_i32(pos.row),
            column: col_i32(pos.col),
        };
        self.model
            .select_without_invalidation(|model| {
                model.extend_copied_value(text, &at(from), &at(to))
            })
            .map_err(rejected)
    }

    // Whether `text`, entered at `source` and copied over `range`, is stored there as one
    // formula. A cell with the Text format is the caller's to rule out.
    pub(crate) fn can_share_copies(
        &mut self,
        sheet: SheetId,
        text: &str,
        source: CellPos,
        range: Range,
    ) -> Result<bool, EngineError> {
        self.model
            .select_without_invalidation(|model| {
                model.can_share_copies(
                    text,
                    (row_i32(source.row), col_i32(source.col)),
                    &area(sheet, range),
                )
            })
            .map_err(rejected)
    }

    // For a range `can_share_copies` accepted, once its first cell holds its copy.
    pub(crate) fn share_first_cell(
        &mut self,
        sheet: SheetId,
        range: Range,
        format: FilledFormat,
    ) -> Result<(), EngineError> {
        past_the_first(range)
            .try_for_each(|cells| self.fill_shared(sheet, range.start, cells, format))
    }

    pub(crate) fn fill_shared(
        &mut self,
        sheet: SheetId,
        source: CellPos,
        cells: Range,
        format: FilledFormat,
    ) -> Result<(), EngineError> {
        let from = (row_i32(source.row), col_i32(source.col));
        let target = area(sheet, cells);
        let shared = self
            .model
            .fill_within(sheet, cells, |model| match format {
                FilledFormat::OfEachCell => model.fill_formula(from, &target),
                FilledFormat::OfSource => model.fill_formula_and_style(from, &target),
            })
            .map_err(rejected)?;
        if !shared {
            return Err(rejected(format!(
                "the formula of {source} could not be shared over {cells}"
            )));
        }
        Ok(())
    }

    pub(crate) fn evaluated_once<T>(&mut self, write: impl FnOnce(&mut Workbook) -> T) -> T {
        let was_paused = self.model.is_evaluation_paused();
        self.model
            .edit_keeping_cells(|model| model.pause_evaluation());
        let written = write(self);
        if !was_paused {
            self.model.edit_keeping_cells(|model| {
                model.resume_evaluation();
                model.evaluate();
            });
        }
        written
    }

    // Ctrl+Enter with a formula every cell can share: true when it was written, false when
    // the cells need their own texts and nothing was.
    pub(crate) fn share_typed(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
    ) -> Result<bool, EngineError> {
        if range.cell_count() < 2
            || self.model.is_edit_group_open()
            || !self.skipped_rows(sheet, range)?.is_empty()
            || self.has_text_format(sheet, range)?
            || !self.can_share_copies(sheet, text, from, range)?
        {
            return Ok(false);
        }
        // The last cell has the longest copy.
        check_input(&self.copied_text(sheet, from, text, range.end)?)?;
        let first = self.copied_text(sheet, from, text, range.start)?;
        self.log_content(sheet, range);
        let filled = self.in_fill_group(sheet, range, |book| {
            book.set_inputs(sheet, range.start, &[vec![first]])?;
            book.share_first_cell(sheet, range, FilledFormat::OfEachCell)
        });
        self.settled(filled).map(|()| true)
    }

    // A formula typed in a cell with the Text format is stored as its text.
    fn has_text_format(&self, sheet: SheetId, range: Range) -> Result<bool, EngineError> {
        let ws = worksheet(self.model.get_model(), sheet)?;
        let targets = TargetFormats::of(self, ws, range);
        Ok((0..i64::from(range.rows())).any(|down| {
            let row = range.start.row.offset(down);
            (0..i64::from(range.cols())).any(|across| {
                let pos = CellPos::new(row, range.start.col.offset(across));
                targets.at(ws, pos) == TargetFormat::Text
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_rest_of_a_range_is_every_cell_but_the_first() {
        for (whole, rest) in [
            ("B2", vec![]),
            ("B2:D2", vec!["C2:D2"]),
            ("B2:B9", vec!["B3:B9"]),
            ("B2:D9", vec!["C2:D2", "B3:D9"]),
        ] {
            let rest: Vec<Range> = rest
                .into_iter()
                .map(|cells| Range::parse_a1(cells).unwrap())
                .collect();
            let whole = Range::parse_a1(whole).unwrap();
            assert_eq!(past_the_first(whole).collect::<Vec<_>>(), rest);
        }
    }
}
