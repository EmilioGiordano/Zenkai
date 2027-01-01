use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use zenkai_engine::{Copied, Engine, EngineError, Workbook, with_large_stack};
use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx, SheetId, WorkbookId};

use crate::clipboard::{self, LeftCopy, TextFields};
use crate::visible_cells::CopyShape;

pub mod special;

// Each block is one engine copy, so their number is capped, not only the cells they hold.
const MAX_COPY_BLOCKS: u64 = 2_000;

// A rectangle the engine copied whole. Blocks paste at their offsets, so a copy that leaves
// out hidden lines lands contiguous with formulas and formats intact.
#[derive(Clone)]
struct ClipBlock {
    copied: Copied,
    source: Range,
    row_offset: u32,
    col_offset: u16,
}

#[derive(Clone)]
pub struct InternalClip {
    blocks: Vec<ClipBlock>,
    pub text: String,
    // Read with the copy: a later paste can change the cells it came from.
    texts: Arc<TextFields>,
    pub cut: bool,
    pub range: Range,
    pub sheet: SheetId,
    pub shape: CopyShape,
    // The cells a paste reads values from and lands as: a whole row or column holds nothing
    // past the used area, so it is clipped there as its blocks are; any other copy is `shape`.
    pub cells: CopyShape,
}

// What a background copy was started against; its result lands only if all of it still holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyStamp {
    pub request: u64,
    pub document: WorkbookId,
    pub generation: u64,
}

// The last copy asked for, which may still be running in the background.
#[derive(Default)]
pub struct RunningCopy {
    request: u64,
    cancel: Arc<AtomicBool>,
    // Until it ends.
    reading: Option<Reading>,
}

struct Reading {
    document: WorkbookId,
    cut: bool,
}

impl RunningCopy {
    // Its result will not land, so it ends early: an edit waits for the workbook it reads.
    pub fn supersede(&mut self) {
        self.request += 1;
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.reading = None;
    }

    pub fn start(&mut self, document: WorkbookId, cut: bool) {
        self.reading = Some(Reading { document, cut });
    }

    pub fn end(&mut self) {
        self.reading = None;
    }

    pub fn is_running(&self) -> bool {
        self.reading.is_some()
    }

    pub fn reads(&self, document: WorkbookId) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|reading| reading.document == document)
    }

    pub fn is_cut(&self) -> bool {
        self.reading.as_ref().is_some_and(|reading| reading.cut)
    }

    pub fn request(&self) -> u64 {
        self.request
    }

    pub fn cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }
}

pub fn is_whole_line(range: Range) -> bool {
    let whole_rows = range.start.col == ColIdx::default() && range.end.col == ColIdx::LAST;
    let whole_cols = range.start.row == RowIdx::default() && range.end.row == RowIdx::LAST;
    whole_rows || whole_cols
}

pub fn copy_still_current(started: CopyStamp, now: Option<CopyStamp>) -> bool {
    now == Some(started)
}

pub enum CopyOutcome {
    Copied(InternalClip),
    NoCells,
    TooLarge,
    TooManyAreas,
    CutNeedsOneArea,
}

fn text_fields(
    workbook: &Workbook,
    sheet: SheetId,
    blocks: &[ClipBlock],
    cancel: &AtomicBool,
) -> Result<TextFields, EngineError> {
    let mut fields = Vec::new();
    for block in blocks {
        let first = block.source.start;
        for pos in block.source.positions() {
            if pos.col == first.col && cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            if workbook.holds_text(sheet, pos) {
                fields.push((
                    block.row_offset + pos.row.get() - first.row.get(),
                    block.col_offset + pos.col.get() - first.col.get(),
                ));
            }
        }
    }
    Ok(TextFields::new(fields))
}

// `areas` is the number of rectangles the copy would take inside the used area.
pub fn refused_for_areas(areas: u64, cut: bool) -> Option<CopyOutcome> {
    // Moving several areas one after another can overwrite the source of a later one.
    if cut && areas > 1 {
        Some(CopyOutcome::CutNeedsOneArea)
    } else if areas > MAX_COPY_BLOCKS {
        Some(CopyOutcome::TooManyAreas)
    } else {
        None
    }
}

impl InternalClip {
    // Raising `cancel` ends it with `EngineError::Cancelled`.
    pub fn copy(
        workbook: &Workbook,
        sheet: SheetId,
        range: Range,
        shape: CopyShape,
        cut: bool,
        cancel: &AtomicBool,
    ) -> Result<CopyOutcome, EngineError> {
        with_large_stack(|| Self::read(workbook, sheet, range, shape, cut, cancel))
    }

    fn read(
        workbook: &Workbook,
        sheet: SheetId,
        range: Range,
        shape: CopyShape,
        cut: bool,
        cancel: &AtomicBool,
    ) -> Result<CopyOutcome, EngineError> {
        // Past the used area there is nothing to read, so the first visible cell stands in:
        // a hidden cell must never be copied in its place.
        let used = shape.within(workbook.used_end(sheet));
        let used = if used.is_empty() {
            match shape.first_cell() {
                Some(cell) => CopyShape::whole(Range::single(cell)),
                None => return Ok(CopyOutcome::NoCells),
            }
        } else {
            used
        };
        if used.cell_count() > clipboard::MAX_COPY_CELLS {
            return Ok(CopyOutcome::TooLarge);
        }
        if let Some(refused) = refused_for_areas(used.block_count(), cut) {
            return Ok(refused);
        }
        // What reads whole lines, or cells of them past the used area, follows their cut too.
        let cut_whole =
            (cut && is_whole_line(range) && shape == CopyShape::whole(range)).then_some(range);
        let blocks = used
            .blocks()
            .into_iter()
            .map(|block| {
                Ok(ClipBlock {
                    copied: workbook.copy_unless_cancelled(
                        sheet,
                        cut_whole.unwrap_or(block.source),
                        cancel,
                    )?,
                    source: block.source,
                    row_offset: block.row_offset,
                    col_offset: block.col_offset,
                })
            })
            .collect::<Result<Vec<_>, EngineError>>()?;
        let text = match blocks.as_slice() {
            [only] => only.copied.text.clone(),
            _ => clipboard::shown_text(workbook, sheet, &used, cancel)?,
        };
        let texts = Arc::new(text_fields(workbook, sheet, &blocks, cancel)?);
        let cells = if is_whole_line(range) {
            used
        } else {
            shape.clone()
        };
        Ok(CopyOutcome::Copied(InternalClip {
            blocks,
            text,
            texts,
            cut,
            range,
            sheet,
            shape,
            cells,
        }))
    }

    pub fn left_copy(&self) -> LeftCopy {
        LeftCopy {
            text: self.text.clone(),
            texts: self.texts.clone(),
        }
    }

    // The rows and columns a paste takes up. Whole lines that leave hidden cells out are no longer
    // as long as the sheet: they end where their values do.
    pub fn pasted_extent(&self) -> (u32, u16) {
        let (mut rows, mut cols) = (self.shape.row_count(), self.shape.col_count());
        if self.range.rows() == MAX_ROWS && rows < MAX_ROWS {
            rows = self.cells.row_count();
        }
        if self.range.cols() == MAX_COLS && cols < MAX_COLS {
            cols = self.cells.col_count();
        }
        (rows, cols)
    }

    // Blocks past the sheet edge would clamp onto the same cells. A single block keeps
    // the engine's own handling of the edge. Whole lines are as long as the sheet, as Excel
    // pastes them only from row 1 or column A; without their hidden cells they paste anywhere.
    pub fn runs_past_the_edge_at(&self, origin: CellPos) -> bool {
        let (rows, cols) = self.pasted_extent();
        let whole_lines_off_the_edge = is_whole_line(self.range)
            && (origin.row.get() + rows > MAX_ROWS
                || u32::from(origin.col.get()) + u32::from(cols) > u32::from(MAX_COLS));
        whole_lines_off_the_edge
            || self.blocks.len() > 1
                && self.blocks.iter().any(|block| {
                    origin.row.get() + block.row_offset + block.source.rows() > MAX_ROWS
                        || u32::from(origin.col.get())
                            + u32::from(block.col_offset)
                            + u32::from(block.source.cols())
                            > u32::from(MAX_COLS)
                })
    }

    // Returns the areas it wrote, which leave out the copied cells past the used area.
    pub fn paste(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        origin: CellPos,
    ) -> Result<Vec<Range>, EngineError> {
        let paste_block =
            |workbook: &mut Workbook, block: &ClipBlock| -> Result<Range, EngineError> {
                let at = CellPos::new(
                    origin.row.offset(i64::from(block.row_offset)),
                    origin.col.offset(i64::from(block.col_offset)),
                );
                workbook.paste(sheet, at, &block.copied, self.cut)?;
                let end = CellPos::new(
                    at.row.offset(i64::from(block.source.rows()) - 1),
                    at.col.offset(i64::from(block.source.cols()) - 1),
                );
                Ok(Range::new(at, end))
            };
        match self.blocks.as_slice() {
            [only] => paste_block(workbook, only).map(|area| vec![area]),
            blocks => workbook.as_one_undo_step_or_nothing(|workbook| {
                blocks
                    .iter()
                    .map(|block| paste_block(workbook, block))
                    .collect()
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visible_cells::{CopyScope, layout_hiding};

    const SHEET: SheetId = SheetId(0);

    fn cell(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn ten_rows_with_formulas() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=10)
            .map(|row| vec![row.to_string(), format!("=A{row}*2")])
            .collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book
    }

    fn copy_visible(
        book: &Workbook,
        selection: &str,
        hidden_rows: &[u32],
        cut: bool,
    ) -> CopyOutcome {
        let selection = range(selection);
        let layout = layout_hiding(hidden_rows, &[]);
        let shape = CopyShape::of(selection, CopyScope::VisibleOnly, &layout);
        InternalClip::copy(book, SHEET, selection, shape, cut, &AtomicBool::new(false)).unwrap()
    }

    fn copied(outcome: CopyOutcome) -> InternalClip {
        match outcome {
            CopyOutcome::Copied(clip) => clip,
            _ => panic!("the copy was refused"),
        }
    }

    fn stamp() -> CopyStamp {
        CopyStamp {
            request: 4,
            document: WorkbookId(1),
            generation: 7,
        }
    }

    #[test]
    fn a_background_copy_lands_when_nothing_changed() {
        assert!(copy_still_current(stamp(), Some(stamp())));
    }

    #[test]
    fn a_background_copy_is_dropped_after_an_edit_a_newer_copy_or_a_switch() {
        let newer_request = CopyStamp {
            request: 5,
            ..stamp()
        };
        assert!(!copy_still_current(stamp(), Some(newer_request)));
        let other_document = CopyStamp {
            document: WorkbookId(2),
            ..stamp()
        };
        assert!(!copy_still_current(stamp(), Some(other_document)));
        let replaced = CopyStamp {
            generation: 8,
            ..stamp()
        };
        assert!(!copy_still_current(stamp(), Some(replaced)));
        assert!(!copy_still_current(stamp(), None));
    }

    #[test]
    fn rows_three_to_five_hidden_paste_as_seven_contiguous_rows_with_shifted_formulas() {
        let mut book = ten_rows_with_formulas();
        let clip = copied(copy_visible(&book, "A1:B10", &[2, 3, 4], false));
        assert_eq!(clip.shape.row_count(), 7);
        assert_eq!(clip.text, "1\t2\n2\t4\n6\t12\n7\t14\n8\t16\n9\t18\n10\t20");
        clip.paste(&mut book, SHEET, cell("D1")).unwrap();
        let values: Vec<String> = (1..=8)
            .map(|row| book.input(SHEET, cell(&format!("D{row}"))))
            .collect();
        assert_eq!(values, ["1", "2", "6", "7", "8", "9", "10", ""]);
        assert_eq!(book.input(SHEET, cell("E1")), "=D1*2");
        assert_eq!(book.input(SHEET, cell("E3")), "=D3*2");
        assert_eq!(book.input(SHEET, cell("E7")), "=D7*2");
        assert_eq!(book.input(SHEET, cell("E8")), "");
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, cell("D1")), "");
        assert_eq!(book.input(SHEET, cell("E7")), "");
    }

    #[test]
    fn a_marked_cut_with_several_areas_is_refused_and_one_area_cuts() {
        let book = ten_rows_with_formulas();
        assert!(matches!(
            copy_visible(&book, "A1:B10", &[2, 3, 4], true),
            CopyOutcome::CutNeedsOneArea
        ));
        assert!(matches!(
            copy_visible(&book, "A1:B10", &[], true),
            CopyOutcome::Copied(clip) if clip.cut
        ));
    }

    #[test]
    fn nothing_visible_inside_the_used_area_never_copies_a_hidden_cell() {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=5).map(|_| vec!["secret".to_string()]).collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        let hidden: Vec<u32> = (0..8).collect();
        let clip = copied(copy_visible(&book, "A1:A10", &hidden, false));
        assert!(!clip.text.contains("secret"));
        clip.paste(&mut book, SHEET, cell("C1")).unwrap();
        assert_eq!(book.input(SHEET, cell("C1")), "");
    }

    #[test]
    fn a_selection_with_nothing_visible_has_no_cells() {
        let book = ten_rows_with_formulas();
        let hidden: Vec<u32> = (0..10).collect();
        assert!(matches!(
            copy_visible(&book, "A1:B10", &hidden, false),
            CopyOutcome::NoCells
        ));
    }

    #[test]
    fn too_many_areas_are_refused_before_any_block_is_built() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, cell("AX3000"), "far").unwrap();
        let hidden_rows: Vec<u32> = (0..3000).filter(|row| row % 2 == 1).collect();
        let hidden_cols: Vec<u16> = (0..50).filter(|col| col % 2 == 1).collect();
        let selection = range("A1:AX3000");
        let layout = layout_hiding(&hidden_rows, &hidden_cols);
        let shape = CopyShape::of(selection, CopyScope::VisibleOnly, &layout);
        assert_eq!(shape.block_count(), 1_500 * 25);
        assert!(matches!(
            InternalClip::copy(
                &book,
                SHEET,
                selection,
                shape,
                false,
                &AtomicBool::new(false)
            )
            .unwrap(),
            CopyOutcome::TooManyAreas
        ));
    }

    #[test]
    fn a_cancelled_copy_of_one_or_several_areas_gives_nothing() {
        let book = ten_rows_with_formulas();
        let selection = range("A1:B10");
        for hidden in [&[][..], &[2, 3, 4]] {
            let layout = layout_hiding(hidden, &[]);
            let shape = CopyShape::of(selection, CopyScope::VisibleOnly, &layout);
            let cancel = AtomicBool::new(true);
            let outcome = InternalClip::copy(&book, SHEET, selection, shape, false, &cancel);
            assert!(matches!(outcome, Err(EngineError::Cancelled)));
        }
    }

    #[test]
    fn a_paste_of_several_areas_that_reaches_past_the_last_row_is_flagged() {
        let book = ten_rows_with_formulas();
        let clip = copied(copy_visible(&book, "A1:B10", &[2, 3, 4], false));
        assert!(!clip.runs_past_the_edge_at(cell("D1")));
        let last_fit = CellPos::new(RowIdx::clamped(i64::from(MAX_ROWS) - 7), cell("D1").col);
        assert!(!clip.runs_past_the_edge_at(last_fit));
        assert!(clip.runs_past_the_edge_at(CellPos::new(
            RowIdx::clamped(i64::from(MAX_ROWS) - 6),
            cell("D1").col
        )));
        assert!(clip.runs_past_the_edge_at(CellPos::new(
            cell("D1").row,
            ColIdx::clamped(i64::from(MAX_COLS) - 1)
        )));
    }

    #[test]
    fn whole_columns_without_their_hidden_rows_reach_as_far_as_their_values() {
        let book = ten_rows_with_formulas();
        let columns = "A1:B1048576";
        let whole = copied(copy_visible(&book, columns, &[], false));
        assert!(!whole.runs_past_the_edge_at(cell("D1")));
        assert!(whole.runs_past_the_edge_at(cell("D2")));
        for hidden in [vec![2, 3, 4], vec![7, 8, 9]] {
            let clip = copied(copy_visible(&book, columns, &hidden, false));
            assert!(!clip.runs_past_the_edge_at(cell("D9")), "{hidden:?}");
            assert!(!clip.runs_past_the_edge_at(cell("D1048570")), "{hidden:?}");
            assert!(clip.runs_past_the_edge_at(cell("D1048571")), "{hidden:?}");
            assert!(clip.runs_past_the_edge_at(cell("XFD1")), "{hidden:?}");
        }
    }

    #[test]
    fn whole_rows_without_their_hidden_columns_reach_as_far_as_their_values() {
        let book = ten_rows_with_formulas();
        let rows = range("A1:XFD2");
        let shape = CopyShape::of(rows, CopyScope::VisibleOnly, &layout_hiding(&[], &[0]));
        let never = AtomicBool::new(false);
        let clip = copied(InternalClip::copy(&book, SHEET, rows, shape, false, &never).unwrap());
        assert!(!clip.runs_past_the_edge_at(cell("C20")));
        assert!(!clip.runs_past_the_edge_at(cell("XFD20")));
        assert!(clip.runs_past_the_edge_at(cell("C1048576")));
    }
}
