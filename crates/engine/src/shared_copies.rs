// Copies of one formula over a range, stored as one formula that every cell shares.

use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::text_convert::TargetFormat;
use crate::text_write::TargetFormats;
use crate::workbook::{Engine, Workbook, area, check_input, col_i32, rejected, row_i32, select};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilledFormat {
    // Each cell keeps its own, with the number format it takes from what the formula reads.
    OfEachCell,
    // Each cell keeps its own as it is.
    Kept,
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

    // For a range `can_share_copies` accepted: no reference leaves the sheet in it, so they
    // only grow towards its end and the last cell has the longest copy.
    pub(crate) fn check_longest_copy(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
    ) -> Result<(), EngineError> {
        self.extended_inputs(sheet, from, text, Range::single(range.end))?
            .iter()
            .flatten()
            .try_for_each(|text| check_input(text))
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
                FilledFormat::Kept => model.fill_formula_keeping_styles(from, &target),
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

    // `block`, the formulas of one column, repeated with their formats over `cells`, which are
    // in that column past it.
    pub(crate) fn repeat_shared(
        &mut self,
        sheet: SheetId,
        block: Range,
        cells: Range,
    ) -> Result<(), EngineError> {
        let (source, target) = (area(sheet, block), area(sheet, cells));
        let repeated = self
            .model
            .fill_within(sheet, cells, |model| {
                model.repeat_formulas(&source, &target)
            })
            .map_err(rejected)?;
        if !repeated {
            return Err(rejected(format!(
                "the formulas of {block} could not be repeated over {cells}"
            )));
        }
        Ok(())
    }

    // Inside a step that is open, which leaves evaluation paused or evaluates each edit.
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
            || !self.skipped_rows(sheet, range)?.is_empty()
            || self.has_text_format(sheet, range)?
            || !self.can_share_copies(sheet, text, from, range)?
        {
            return Ok(false);
        }
        self.check_longest_copy(sheet, from, text, range)?;
        let first = self.extended_inputs(sheet, from, text, Range::single(range.start))?;
        self.log_content(sheet, range);
        let write = |book: &mut Workbook| {
            book.set_inputs(sheet, range.start, &first)?;
            book.share_first_cell(sheet, range, FilledFormat::OfEachCell)
        };
        let filled = if self.model.is_edit_group_open() {
            self.evaluated_once(write).and_then(|()| {
                self.model
                    .select_without_invalidation(|model| select(model, sheet, range))
            })
        } else {
            self.in_fill_group(sheet, range, write)
        };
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

    const SHEET: SheetId = SheetId(0);
    const FILLED: [&str; 2] = ["C1:C2000", "E1:F2000"];
    const FILLED_CELLS: usize = 6000;

    fn cell(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn texts(book: &Workbook) -> Vec<String> {
        ["C1", "C2000", "E1", "F1", "E2000", "F2000", "H1"]
            .map(|a1| book.cell(SHEET, cell(a1)).text)
            .to_vec()
    }

    fn book() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (a1, text) in [("A1", "7"), ("A2000", "9"), ("H1", "=C2000+F1")] {
            book.set_input(SHEET, cell(a1), text).unwrap();
        }
        book
    }

    fn fill_areas(book: &mut Workbook) -> Result<(), EngineError> {
        FILLED.iter().try_for_each(|filled| {
            let filled = range(filled);
            book.fill_with(SHEET, cell("C1"), "=$A1*2", filled)
        })
    }

    #[test]
    fn areas_filled_inside_an_open_step_share_their_formula_and_are_one_step() {
        let mut book = book();
        book.set_input(SHEET, cell("J1"), "=RAND()").unwrap();
        let empty = texts(&book);
        let (depth, bytes) = (book.undo_depth(), book.undo_history_bytes());
        let evaluated = book
            .as_one_undo_step(|book| {
                fill_areas(book)?;
                Ok((texts(book), book.cell(SHEET, cell("J1")).text))
            })
            .unwrap();
        let filled: Vec<String> = ["14", "18", "14", "14", "18", "18", "32"]
            .map(str::to_string)
            .to_vec();
        assert_eq!(texts(&book), filled);
        assert_eq!(
            evaluated,
            (filled.clone(), book.cell(SHEET, cell("J1")).text),
            "ending the step evaluates nothing again"
        );
        let step = book.undo_history_bytes() - bytes;
        assert!(step < FILLED_CELLS, "a text for each cell: {step} bytes");
        assert_eq!(book.undo_depth(), depth + 1);
        book.undo().unwrap();
        assert_eq!(texts(&book), empty);
        assert_eq!(book.undo_depth(), depth);
        book.redo().unwrap();
        assert_eq!(texts(&book), filled);
    }

    #[test]
    fn a_later_area_refused_inside_an_open_step_takes_back_the_shared_ones() {
        let mut book = book();
        let empty = texts(&book);
        let depth = book.undo_depth();
        let fill_and_refuse = |book: &mut Workbook| {
            fill_areas(book)?;
            book.fill_with(SHEET, cell("C1"), "=$A1*2", range("K1:L600000"))
        };
        let refused = book.as_one_undo_step_or_nothing(fill_and_refuse);
        assert!(matches!(refused, Err(EngineError::FillTooManyCells)));
        assert_eq!((texts(&book), book.undo_depth()), (empty.clone(), depth));

        let refused = book.as_one_undo_step(fill_and_refuse);
        assert!(matches!(refused, Err(EngineError::FillTooManyCells)));
        book.take_back_past(depth).unwrap();
        assert_eq!((texts(&book), book.undo_depth()), (empty, depth));

        fill_areas(&mut book).unwrap();
        book.set_input(SHEET, cell("A2000"), "1").unwrap();
        assert_eq!(book.cell(SHEET, cell("F2000")).text, "2");
    }

    #[test]
    fn a_fill_inside_a_paused_step_leaves_the_evaluation_to_its_end() {
        let mut book = book();
        book.model
            .edit_keeping_cells(|model| model.begin_edit_group())
            .unwrap();
        fill_areas(&mut book).unwrap();
        assert!(book.model.is_evaluation_paused());
        assert_eq!(book.cell(SHEET, cell("H1")).text, "0");
        book.model
            .edit_keeping_cells(|model| model.end_edit_group())
            .unwrap();
        assert_eq!(book.cell(SHEET, cell("H1")).text, "32");
    }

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
