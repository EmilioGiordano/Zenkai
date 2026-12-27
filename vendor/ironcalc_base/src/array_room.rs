use std::mem::size_of;

use crate::{
    calc_result::CalcResult,
    expressions::{parser::ArrayNode, token::Error, types::CellReferenceIndex},
    model::Model,
};

/// What one array may take: 44 million numbers in one row, or 16 million in one column. A constant,
/// as with the memory of the computer the same file would give other values on another one. Excel
/// has no such limit.
pub(crate) const MAX_ARRAY_BYTES: usize = 1024 * 1024 * 1024;

// About what the allocator adds to each row and to each text.
const ALLOCATION_BYTES: usize = 16;

/// The bytes left for the texts of an array that is being built.
pub(crate) struct ArrayRoom {
    text_bytes: usize,
}

impl ArrayRoom {
    /// Whether the text of one more element fits. The element itself is counted from the start.
    #[inline]
    pub(crate) fn fits(&mut self, element: &ArrayNode) -> bool {
        let ArrayNode::String(text) = element else {
            return true;
        };
        match self.text_bytes.checked_sub(ALLOCATION_BYTES + text.len()) {
            Some(left) => {
                self.text_bytes = left;
                true
            }
            None => false,
        }
    }
}

fn array_bytes(rows: usize, columns: usize) -> Option<usize> {
    columns
        .checked_mul(size_of::<ArrayNode>())?
        .checked_add(size_of::<Vec<ArrayNode>>() + ALLOCATION_BYTES)?
        .checked_mul(rows)
}

#[cold]
pub(crate) fn array_too_large(cell: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::VALUE,
        cell,
        "The array takes too much memory".to_string(),
    )
}

impl Model<'_> {
    /// To be asked before an array is built. `#VALUE!` when its elements alone take too much.
    pub(crate) fn room_for_array(
        &self,
        rows: usize,
        columns: usize,
        cell: CellReferenceIndex,
    ) -> Result<ArrayRoom, CalcResult> {
        array_bytes(rows, columns)
            .and_then(|bytes| self.max_array_bytes.checked_sub(bytes))
            .map(|text_bytes| ArrayRoom { text_bytes })
            .ok_or_else(|| array_too_large(cell))
    }
}
