use zenkai_engine::{Blanks, Engine, EngineError, Orientation, PasteContent, Workbook};
use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx, SheetId};

use super::{ClipBlock, InternalClip};
use crate::clipboard;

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    PastSheetEdge,
    TransposeBlocked,
}

// The merged cells that decide a transposed paste: those of the sheet copied from and those
// of the sheet pasted into.
#[derive(Clone, Copy)]
pub struct Merges<'a> {
    pub source: &'a [Range],
    pub target: &'a [Range],
}

impl InternalClip {
    // Rows and columns the paste covers: the copied block, turned over when transposed.
    pub fn pasted_size(&self, orientation: Orientation) -> (u32, u16) {
        let (rows, cols) = (self.shape.row_count(), self.shape.col_count());
        match orientation {
            Orientation::AsCopied => (rows, cols),
            Orientation::Transposed => (u32::from(cols), u16::try_from(rows).unwrap_or(u16::MAX)),
        }
    }

    pub fn special_refusal(
        &self,
        sheet: SheetId,
        origin: CellPos,
        orientation: Orientation,
        merges: Merges<'_>,
    ) -> Option<Refusal> {
        let (rows, cols) = self.pasted_size(orientation);
        let end_row = i64::from(origin.row.get()) + i64::from(rows) - 1;
        let end_col = i64::from(origin.col.get()) + i64::from(cols) - 1;
        if end_row >= i64::from(MAX_ROWS) || end_col >= i64::from(MAX_COLS) {
            return Some(Refusal::PastSheetEdge);
        }
        if orientation == Orientation::AsCopied {
            return None;
        }
        let target = Range::new(
            origin,
            CellPos::new(RowIdx::clamped(end_row), ColIdx::clamped(end_col)),
        );
        let over_the_source = self.sheet == sheet && target.intersects(&self.range);
        let over_merged = merges
            .target
            .iter()
            .any(|merged| merged.intersects(&target))
            || merges
                .source
                .iter()
                .any(|merged| merged.intersects(&self.range));
        (over_the_source || over_merged).then_some(Refusal::TransposeBlocked)
    }

    // Callers check `special_refusal` first: the engine writes nothing for a block it
    // refuses, but a paste of several blocks would stop half way.
    pub fn paste_special(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        origin: CellPos,
        choice: Choice,
    ) -> Result<(), EngineError> {
        let Choice {
            content,
            orientation,
        } = choice;
        let content = match content {
            Content::All if orientation == Orientation::AsCopied => {
                return self.paste(workbook, sheet, origin);
            }
            Content::Values => return self.paste_values(workbook, sheet, origin, orientation),
            Content::All => PasteContent::All,
            Content::Formulas => PasteContent::Formulas,
            Content::Formats => PasteContent::Formats,
        };
        let paste_block = |workbook: &mut Workbook, block: &ClipBlock| {
            let (row_offset, col_offset) = match orientation {
                Orientation::AsCopied => (block.row_offset, u32::from(block.col_offset)),
                Orientation::Transposed => (u32::from(block.col_offset), block.row_offset),
            };
            let at = CellPos::new(
                origin.row.offset(i64::from(row_offset)),
                origin.col.offset(i64::from(col_offset)),
            );
            workbook.paste_special(
                sheet,
                Range::single(at),
                &block.copied,
                content,
                orientation,
                Blanks::Paste,
            )
        };
        match self.blocks.as_slice() {
            [only] => paste_block(workbook, only),
            blocks => workbook.as_one_undo_step(|workbook| {
                blocks
                    .iter()
                    .try_for_each(|block| paste_block(workbook, block))
            }),
        }
    }

    // The values shown in the copied cells, with no formula and no format, as Paste Values.
    fn paste_values(
        &self,
        workbook: &mut Workbook,
        sheet: SheetId,
        origin: CellPos,
        orientation: Orientation,
    ) -> Result<(), EngineError> {
        let rows = clipboard::cell_values(workbook, self.sheet, &self.shape);
        let rows = match orientation {
            Orientation::AsCopied => rows,
            Orientation::Transposed => transposed(&rows),
        };
        workbook.set_inputs(sheet, origin, &rows)
    }
}

fn transposed(rows: &[Vec<String>]) -> Vec<Vec<String>> {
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
