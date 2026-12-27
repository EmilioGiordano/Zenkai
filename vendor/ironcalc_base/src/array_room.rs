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

fn bytes_of_rows<T>(rows: usize, columns: usize) -> Option<usize> {
    columns
        .checked_mul(size_of::<T>())?
        .checked_add(size_of::<Vec<T>>() + ALLOCATION_BYTES)?
        .checked_mul(rows)
}

/// The rows and the columns of a reference.
pub(crate) fn reference_size(
    left: CellReferenceIndex,
    right: CellReferenceIndex,
) -> (usize, usize) {
    let length = |first: i32, last: i32| usize::try_from(last - first + 1).unwrap_or(0);
    (
        length(left.row, right.row),
        length(left.column, right.column),
    )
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
        self.room_for::<ArrayNode>(rows, columns, cell)
            .map(|text_bytes| ArrayRoom { text_bytes })
    }

    /// The same for rows of any other value, giving the bytes left.
    pub(crate) fn room_for<T>(
        &self,
        rows: usize,
        columns: usize,
        cell: CellReferenceIndex,
    ) -> Result<usize, CalcResult> {
        bytes_of_rows::<T>(rows, columns)
            .and_then(|bytes| self.max_array_bytes.checked_sub(bytes))
            .ok_or_else(|| array_too_large(cell))
    }
}
