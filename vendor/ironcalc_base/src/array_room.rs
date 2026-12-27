use std::mem::{size_of, size_of_val};

use crate::{
    calc_result::CalcResult,
    expressions::{parser::ArrayNode, token::Error, types::CellReferenceIndex},
    model::Model,
};

/// What the arrays that a formula holds at once may take: 44 million numbers in one row, or 16
/// million in one column. A constant, as with the memory of the computer the same file would give
/// other values on another one. Excel has no such limit.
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
        match self.text_bytes.checked_sub(text_bytes(element)) {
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

fn refusal(cell: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::VALUE,
        cell,
        "The array takes too much memory".to_string(),
    )
}

// What the text of an element adds to the element itself.
#[inline]
fn text_bytes(element: &ArrayNode) -> usize {
    match element {
        ArrayNode::String(text) => ALLOCATION_BYTES + text.len(),
        _ => 0,
    }
}

fn bytes_of_array(rows: &[Vec<ArrayNode>]) -> usize {
    rows.iter()
        .map(|row| {
            let texts: usize = row.iter().map(text_bytes).sum();
            size_of::<Vec<ArrayNode>>() + ALLOCATION_BYTES + size_of_val(row.as_slice()) + texts
        })
        .sum()
}

impl Model<'_> {
    /// Refuses an array. The formula is `#VALUE!` from here on, whatever the functions around make
    /// of the error, unless one that looks for errors takes it (see [`Model::take_refusal`]).
    #[cold]
    pub(crate) fn array_too_large(&mut self, cell: CellReferenceIndex) -> CalcResult {
        self.is_array_refused = true;
        refusal(cell)
    }

    /// What `evaluate` gives, or the error when an array was refused in it, which is then only of
    /// this value and not of the formula. The flag says which.
    pub(crate) fn evaluate_apart(
        &mut self,
        cell: CellReferenceIndex,
        evaluate: impl FnOnce(&mut Self) -> CalcResult,
    ) -> (CalcResult, bool) {
        let held = self.live_bytes;
        let was_refused = std::mem::take(&mut self.is_array_refused);
        let value = evaluate(self);
        if std::mem::replace(&mut self.is_array_refused, was_refused) {
            self.live_bytes = held;
            (refusal(cell), true)
        } else {
            (value, false)
        }
    }

    /// For the functions that look for a `#VALUE!`: IFERROR, ISERROR, ISERR and ERROR.TYPE.
    pub(crate) fn take_refusal(
        &mut self,
        cell: CellReferenceIndex,
        evaluate: impl FnOnce(&mut Self) -> CalcResult,
    ) -> CalcResult {
        self.evaluate_apart(cell, evaluate).0
    }

    /// Ends a step of a function, as a call of MAP or one element of a result: only the `held` bytes
    /// from before it are left. True when an array was refused, as going on would be in vain.
    #[inline]
    pub(crate) fn end_step(&mut self, held: usize) -> bool {
        self.live_bytes = held;
        self.is_array_refused
    }

    /// To be asked before an array is built, and counts it as held from then on. `#VALUE!` when
    /// its elements alone take too much with what the formula already holds.
    pub(crate) fn room_for_array(
        &mut self,
        rows: usize,
        columns: usize,
        cell: CellReferenceIndex,
    ) -> Result<ArrayRoom, CalcResult> {
        self.room_for::<ArrayNode>(rows, columns, cell)?;
        Ok(ArrayRoom {
            text_bytes: self.max_array_bytes.saturating_sub(self.live_bytes),
        })
    }

    /// The same for rows of any other value, giving the bytes they take.
    pub(crate) fn room_for<T>(
        &mut self,
        rows: usize,
        columns: usize,
        cell: CellReferenceIndex,
    ) -> Result<usize, CalcResult> {
        match bytes_of_rows::<T>(rows, columns) {
            Some(bytes) if self.has_room_for(bytes) => {
                self.live_bytes += bytes;
                Ok(bytes)
            }
            _ => Err(self.array_too_large(cell)),
        }
    }

    pub(crate) fn has_room_for(&self, bytes: usize) -> bool {
        bytes <= self.max_array_bytes.saturating_sub(self.live_bytes)
    }

    /// Counts the text of an element kept in an array that is built while other nodes are
    /// evaluated, which an [`ArrayRoom`] would not tell them. False when it does not fit.
    #[inline]
    pub(crate) fn has_room_for_text(&mut self, element: &ArrayNode) -> bool {
        let bytes = text_bytes(element);
        let fits = self.has_room_for(bytes);
        self.live_bytes = self.live_bytes.saturating_add(bytes);
        fits
    }

    /// Once `value` is evaluated the formula holds it and the `held` bytes from before, and
    /// nothing else of what it took. It becomes `#VALUE!` when that is too much.
    #[inline]
    pub(crate) fn leave_only(
        &mut self,
        held: usize,
        value: &mut CalcResult,
        cell: CellReferenceIndex,
    ) {
        self.live_bytes = held;
        if matches!(value, CalcResult::Array(_)) {
            self.leave_array(value, cell);
        }
    }

    #[inline(never)]
    fn leave_array(&mut self, value: &mut CalcResult, cell: CellReferenceIndex) {
        let CalcResult::Array(rows) = value else {
            return;
        };
        let bytes = bytes_of_array(rows);
        if self.has_room_for(bytes) {
            self.live_bytes += bytes;
        } else {
            *value = self.array_too_large(cell);
        }
    }
}
