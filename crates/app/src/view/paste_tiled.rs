use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{Engine, MAX_FILL_CELLS};
use zenkai_types::{CellPos, MAX_COLS, MAX_ROWS, Range, SheetId};

use super::Workspace;
use super::paste_special_run::{CancelPaste, PasteKind, Pasting};
use super::remove_duplicates::Origin;
use crate::clipboard::PastedValue;
use crate::internal_clip::{InternalClip, is_whole_line};
use crate::paste_special::State;

// The lines of a copied block along one axis. `held` is smaller than `size` when a whole row
// or column was copied: nothing past the used area is held.
#[derive(Clone, Copy)]
struct Block {
    size: u32,
    held: u32,
}

impl Block {
    const ONE: Block = Block { size: 1, held: 1 };

    // Excel's rule: one selected line takes the whole block, an exact multiple repeats it, and
    // anything else (`None`) pastes once. Excel fills the sheet to its end; this stops at `used`.
    fn lines_over(self, start: u32, selected: u32, used: u32, sheet: u32) -> Option<u32> {
        let filled = if selected == 1 { self.size } else { selected };
        if !filled.is_multiple_of(self.size) || start + filled > sheet {
            return None;
        }
        if filled == self.size {
            Some(self.held)
        } else if self.held < self.size {
            None
        } else if filled == sheet {
            Some((used.div_ceil(self.size) * self.size).min(filled))
        } else {
            Some(filled)
        }
    }
}

fn filled_area(selection: Range, rows: Block, cols: Block, used_end: CellPos) -> Option<Range> {
    let start = selection.start;
    let height = rows.lines_over(
        start.row.get(),
        selection.rows(),
        used_end.row.get() + 1,
        MAX_ROWS,
    )?;
    let width = cols.lines_over(
        u32::from(start.col.get()),
        u32::from(selection.cols()),
        u32::from(used_end.col.get()) + 1,
        u32::from(MAX_COLS),
    )?;
    let end = CellPos::new(
        start.row.offset(i64::from(height) - 1),
        start.col.offset(i64::from(width) - 1),
    );
    Some(Range::new(start, end))
}

pub(super) fn one_value(rows: &[Vec<PastedValue>]) -> Option<&PastedValue> {
    match rows {
        [row] => match row.as_slice() {
            [value] => Some(value),
            _ => None,
        },
        _ => None,
    }
}

impl Workspace {
    // Fill is only ever an addition: whatever cannot be filled (a cut, a selection that is not
    // a multiple, merged cells, a fill past the limit, a busy workbook) is pasted once.
    pub(super) fn tiled_target(&self, clip: &InternalClip, selection: Range) -> Option<Range> {
        if clip.cut || self.paste_run.is_some() {
            return None;
        }
        let rows = Block {
            size: clip.shape.row_count(),
            held: clip.cells.row_count(),
        };
        let cols = Block {
            size: u32::from(clip.shape.col_count()),
            held: u32::from(clip.cells.col_count()),
        };
        let target = self.fill_target(selection, rows, cols)?;
        let once = (target.rows(), u32::from(target.cols())) == (rows.held, cols.held);
        (!once || !is_whole_line(clip.range)).then_some(target)
    }

    // A formula in the text is pasted once: which cell Excel reads it from is not known.
    pub(super) fn one_value_target(&self, value: &PastedValue, selection: Range) -> Option<Range> {
        let workbook = self.documents.active()?.workbook()?;
        if matches!(value, PastedValue::Typed(input) if workbook.is_formula(input)) {
            return None;
        }
        self.fill_target(selection, Block::ONE, Block::ONE)
    }

    fn fill_target(&self, selection: Range, rows: Block, cols: Block) -> Option<Range> {
        if selection.cell_count() <= 1 {
            return None;
        }
        let document = self.documents.active()?;
        let sheet = document.sheet;
        let (merged, used_end) = {
            let workbook = document.workbook()?;
            (workbook.merged(sheet), workbook.used_end(sheet))
        };
        filled_area(selection, rows, cols, used_end)
            .filter(|target| target.cell_count() <= MAX_FILL_CELLS)
            .filter(|target| !merged.iter().any(|merge| merge.intersects(target)))
    }

    pub(super) fn paste_tiled(
        &mut self,
        clip: Arc<InternalClip>,
        target: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let origin = Origin::of(document, self.grid.read(cx).selection());
        self.clipboard_source = Some(clip.clone());
        let pasting = Pasting {
            origin,
            state: State::new(false),
            kind: PasteKind::Plain,
            clip,
            target,
            runs: vec![target],
            cancel: CancelPaste::default(),
        };
        self.begin_paste_special(pasting, window, cx);
    }

    pub(super) fn fill_with_outside_value(
        &mut self,
        sheet: SheetId,
        value: PastedValue,
        target: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = self.edit_over(sheet, window, cx, move |workbook, sheet| {
            value.fill(workbook, sheet, target.start, target)?;
            workbook.areas_around_skipped(sheet, &[target])
        });
        if !written {
            return;
        }
        self.grid.update(cx, |grid, cx| {
            grid.set_marquee(&[], cx);
            grid.select(target.start, target.end, cx);
        });
    }
}
