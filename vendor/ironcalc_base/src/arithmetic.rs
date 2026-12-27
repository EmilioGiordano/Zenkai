use std::borrow::Cow;

use crate::{
    calc_result::CalcResult,
    cast::{array_node_to_string, NumberOrArray, StringOrArray, ValueOrArray},
    expressions::{
        parser::{ArrayNode, Node},
        token::{Error, OpCompare},
        types::CellReferenceIndex,
    },
    functions::{math_and_trigonometry::array_size::check_array_size, util::compare_values},
    model::Model,
    text_limit::{text_length, text_too_long, MAX_TEXT_LENGTH},
};

// What one `&` may build into an array, the nodes of its elements included. Each text stays
// within MAX_TEXT_LENGTH, but a million of them would still hold 32 GB or more. Excel has no
// such limit; past it the result is the `#VALUE!` of a text too long.
pub(crate) const MAX_TEXT_ARRAY_BYTES: usize = 256 * 1024 * 1024;
// An element's node plus about what the allocator adds to its text, so a million short texts
// count for what they hold and not only for their bytes.
pub(crate) const BYTES_PER_ELEMENT: usize = std::mem::size_of::<ArrayNode>() + 16;
// The text a function may walk again for every element of an array, a second or a few of work:
// nothing of it is held, so it may pass what an array holds. Excel has no such limit either.
pub(crate) const MAX_TEXT_WALKED: usize = 4 * MAX_TEXT_ARRAY_BYTES;

/// Maps an output index `i` back to the source array index, applying Excel's
/// size-1 broadcasting rule: a length-1 dimension repeats its only element, an
/// equal-length dimension maps one-to-one, and any other mismatch is out of range.
pub(crate) fn bcast_idx(len: usize, i: usize) -> Option<usize> {
    if len == 1 {
        Some(0)
    } else if i < len {
        Some(i)
    } else {
        None
    }
}

struct TextPiece<'a> {
    text: Cow<'a, str>,
    length: usize,
}

impl<'a> TextPiece<'a> {
    fn new(text: Cow<'a, str>) -> Self {
        let length = text_length(&text);
        TextPiece { text, length }
    }

    fn from_node(node: &'a ArrayNode) -> Result<Self, Error> {
        match node {
            ArrayNode::String(s) => Ok(TextPiece::new(Cow::Borrowed(s))),
            other => array_node_to_string(other).map(|s| TextPiece::new(Cow::Owned(s))),
        }
    }
}

// An array's elements are read as text one at a time, so no copy of the operand is kept.
enum ConcatOperand<'a> {
    Text(TextPiece<'a>),
    Array(&'a [Vec<ArrayNode>]),
}

impl<'a> ConcatOperand<'a> {
    fn new(operand: &'a StringOrArray) -> Self {
        match operand {
            StringOrArray::String(s) => ConcatOperand::Text(TextPiece::new(Cow::Borrowed(s))),
            StringOrArray::Array(a) => ConcatOperand::Array(a),
        }
    }

    // A text has no shape of its own: it repeats over the shape of the other operand.
    fn dims(&self) -> (usize, usize) {
        match self {
            ConcatOperand::Text(_) => (0, 0),
            ConcatOperand::Array(a) => (a.len(), a.first().map(|r| r.len()).unwrap_or(0)),
        }
    }

    fn piece(&self, row: usize, column: usize) -> Option<Result<TextPiece<'_>, Error>> {
        match self {
            ConcatOperand::Text(piece) => Some(Ok(TextPiece {
                text: Cow::Borrowed(piece.text.as_ref()),
                length: piece.length,
            })),
            ConcatOperand::Array(a) => {
                let columns = a.first().map(|r| r.len()).unwrap_or(0);
                bcast_idx(a.len(), row)
                    .and_then(|i| a.get(i))
                    .and_then(|r| bcast_idx(columns, column).and_then(|j| r.get(j)))
                    .map(TextPiece::from_node)
            }
        }
    }
}

/// The two texts one element of `&` joins, or the error it gives, as in Excel: `#VALUE!`
/// for a missing element, the left error before the right one, and `#VALUE!` when the two
/// texts together are longer than a text can be.
fn joined<'a>(
    left: Option<Result<TextPiece<'a>, Error>>,
    right: Option<Result<TextPiece<'a>, Error>>,
) -> Result<(TextPiece<'a>, TextPiece<'a>), Error> {
    match (left, right) {
        (Some(Ok(l)), Some(Ok(r))) if l.length + r.length > MAX_TEXT_LENGTH => Err(Error::VALUE),
        (Some(Ok(l)), Some(Ok(r))) => Ok((l, r)),
        (Some(Err(e)), Some(_)) | (Some(Ok(_)), Some(Err(e))) => Err(e),
        _ => Err(Error::VALUE),
    }
}

impl<'a> Model<'a> {
    // An element of an array as a number, by the same rules as the value of a cell.
    pub(crate) fn element_to_number(&self, value: &ArrayNode) -> Result<f64, Error> {
        match value {
            ArrayNode::Number(f) => Ok(*f),
            ArrayNode::Boolean(b) => Ok(if *b { 1.0 } else { 0.0 }),
            ArrayNode::String(s) => self.cast_number(s).ok_or(Error::VALUE),
            ArrayNode::Error(err) => Err(err.clone()),
            ArrayNode::Empty => Ok(0.0),
        }
    }

    /// Applies `op` element‐wise for arrays/numbers.
    pub(crate) fn handle_arithmetic(
        &mut self,
        left: &Node,
        right: &Node,
        cell: CellReferenceIndex,
        op: &dyn Fn(f64, f64) -> Result<f64, Error>,
    ) -> CalcResult {
        let l = match self.get_number_or_array(left, cell) {
            Ok(f) => f,
            Err(s) => {
                return s;
            }
        };
        let r = match self.get_number_or_array(right, cell) {
            Ok(f) => f,
            Err(s) => {
                return s;
            }
        };
        match (l, r) {
            // -----------------------------------------------------
            // Case 1: Both are numbers
            // -----------------------------------------------------
            (NumberOrArray::Number(f1), NumberOrArray::Number(f2)) => match op(f1, f2) {
                Ok(x) => CalcResult::Number(x),
                Err(Error::DIV) => CalcResult::Error {
                    error: Error::DIV,
                    origin: cell,
                    message: "Divide by 0".to_string(),
                },
                Err(Error::VALUE) => CalcResult::Error {
                    error: Error::VALUE,
                    origin: cell,
                    message: "Invalid number".to_string(),
                },
                Err(e) => CalcResult::Error {
                    error: e,
                    origin: cell,
                    message: "Unknown error".to_string(),
                },
            },

            // -----------------------------------------------------
            // Case 2: left is Number, right is Array
            // -----------------------------------------------------
            (NumberOrArray::Number(f1), NumberOrArray::Array(a2)) => {
                let mut array = Vec::with_capacity(a2.len());
                for row in a2 {
                    let mut data_row = Vec::with_capacity(row.len());
                    for node in row {
                        match self.element_to_number(&node) {
                            Ok(f2) => match op(f1, f2) {
                                Ok(x) => data_row.push(ArrayNode::Number(x)),
                                Err(Error::DIV) => data_row.push(ArrayNode::Error(Error::DIV)),
                                Err(Error::VALUE) => data_row.push(ArrayNode::Error(Error::VALUE)),
                                Err(e) => data_row.push(ArrayNode::Error(e)),
                            },
                            Err(err) => data_row.push(ArrayNode::Error(err)),
                        }
                    }
                    array.push(data_row);
                }
                CalcResult::Array(array)
            }

            // -----------------------------------------------------
            // Case 3: left is Array, right is Number
            // -----------------------------------------------------
            (NumberOrArray::Array(a1), NumberOrArray::Number(f2)) => {
                let mut array = Vec::with_capacity(a1.len());
                for row in a1 {
                    let mut data_row = Vec::with_capacity(row.len());
                    for node in row {
                        match self.element_to_number(&node) {
                            Ok(f1) => match op(f1, f2) {
                                Ok(x) => data_row.push(ArrayNode::Number(x)),
                                Err(Error::DIV) => data_row.push(ArrayNode::Error(Error::DIV)),
                                Err(Error::VALUE) => data_row.push(ArrayNode::Error(Error::VALUE)),
                                Err(e) => data_row.push(ArrayNode::Error(e)),
                            },
                            Err(err) => data_row.push(ArrayNode::Error(err)),
                        }
                    }
                    array.push(data_row);
                }
                CalcResult::Array(array)
            }

            // -----------------------------------------------------
            // Case 4: Both are arrays
            // -----------------------------------------------------
            (NumberOrArray::Array(a1), NumberOrArray::Array(a2)) => {
                let n1 = a1.len();
                let m1 = a1.first().map(|r| r.len()).unwrap_or(0);
                let n2 = a2.len();
                let m2 = a2.first().map(|r| r.len()).unwrap_or(0);
                let n = n1.max(n2);
                let m = m1.max(m2);
                if let Err(error) = self.room_for_array(n, m, cell) {
                    return error;
                }

                let mut array = Vec::with_capacity(n);
                for i in 0..n {
                    let row1 = bcast_idx(n1, i).and_then(|ri| a1.get(ri));
                    let row2 = bcast_idx(n2, i).and_then(|ri| a2.get(ri));

                    let mut data_row = Vec::with_capacity(m);
                    for j in 0..m {
                        let val1 = row1.and_then(|r| bcast_idx(m1, j).and_then(|cj| r.get(cj)));
                        let val2 = row2.and_then(|r| bcast_idx(m2, j).and_then(|cj| r.get(cj)));

                        match (val1, val2) {
                            (Some(v1), Some(v2)) => {
                                match (self.element_to_number(v1), self.element_to_number(v2)) {
                                    (Ok(f1), Ok(f2)) => match op(f1, f2) {
                                        Ok(x) => data_row.push(ArrayNode::Number(x)),
                                        Err(Error::DIV) => {
                                            data_row.push(ArrayNode::Error(Error::DIV))
                                        }
                                        Err(Error::VALUE) => {
                                            data_row.push(ArrayNode::Error(Error::VALUE))
                                        }
                                        Err(e) => data_row.push(ArrayNode::Error(e)),
                                    },
                                    (Err(e), _) | (_, Err(e)) => data_row.push(ArrayNode::Error(e)),
                                }
                            }
                            // Mismatched dimensions => #VALUE!
                            _ => data_row.push(ArrayNode::Error(Error::VALUE)),
                        }
                    }
                    array.push(data_row);
                }
                CalcResult::Array(array)
            }
        }
    }

    /// Applies the concatenation operator (`&`) element-wise.
    /// When either operand is a range or array the result is an array of strings;
    /// when both are scalars the result is a single String.
    pub(crate) fn handle_concatenate(
        &mut self,
        left: &Node,
        right: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let l = match self.get_string_or_array(left, cell) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let r = match self.get_string_or_array(right, cell) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let (l, r) = (ConcatOperand::new(&l), ConcatOperand::new(&r));

        if matches!((&l, &r), (ConcatOperand::Text(_), ConcatOperand::Text(_))) {
            return match joined(l.piece(0, 0), r.piece(0, 0)) {
                Ok((s1, s2)) => CalcResult::String(format!("{}{}", s1.text, s2.text)),
                Err(_) => text_too_long(cell),
            };
        }

        let (n1, m1) = l.dims();
        let (n2, m2) = r.dims();
        let rows = n1.max(n2);
        let cols = m1.max(m2);
        let elements = rows.saturating_mul(cols);

        // A row broadcast against a column holds more elements than either operand, limited
        // as SEQUENCE is; an array no larger than an operand is not, as a whole column already
        // holds 1,048,576. #VALUE!, as #ERROR! is not an xlsx error value.
        if elements > (n1 * m1).max(n2 * m2) {
            if let Some((_, message)) = check_array_size(rows, cols) {
                return CalcResult::new_error(Error::VALUE, cell, message);
            }
        }

        // Counted before any element is built, so a refused array never builds one.
        let mut bytes = elements.saturating_mul(BYTES_PER_ELEMENT);
        let mut positions = (0..rows).flat_map(|ri| (0..cols).map(move |ci| (ri, ci)));
        while bytes <= MAX_TEXT_ARRAY_BYTES {
            let Some((ri, ci)) = positions.next() else {
                break;
            };
            if let Ok((s1, s2)) = joined(l.piece(ri, ci), r.piece(ri, ci)) {
                bytes += s1.text.len() + s2.text.len();
            }
        }
        if bytes > MAX_TEXT_ARRAY_BYTES {
            return CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("Array of texts larger than {MAX_TEXT_ARRAY_BYTES} bytes"),
            );
        }

        CalcResult::Array(
            (0..rows)
                .map(|ri| {
                    (0..cols)
                        .map(|ci| match joined(l.piece(ri, ci), r.piece(ri, ci)) {
                            Ok((s1, s2)) => ArrayNode::String(format!("{}{}", s1.text, s2.text)),
                            Err(e) => ArrayNode::Error(e),
                        })
                        .collect()
                })
                .collect(),
        )
    }

    /// Applies a comparison operator element-wise.
    /// When either operand is a range or array the result is an array of booleans;
    /// when both are scalars the result is a single Boolean.
    pub(crate) fn handle_comparison(
        &mut self,
        left: &Node,
        right: &Node,
        cell: CellReferenceIndex,
        kind: &OpCompare,
    ) -> CalcResult {
        let l = match self.get_value_or_array(left, cell) {
            Ok(v) => v,
            Err(e) => return e,
        };
        let r = match self.get_value_or_array(right, cell) {
            Ok(v) => v,
            Err(e) => return e,
        };

        let apply = |lv: &CalcResult, rv: &CalcResult| -> bool {
            let cmp = compare_values(lv, rv);
            match kind {
                OpCompare::Equal => cmp == 0,
                OpCompare::LessThan => cmp == -1,
                OpCompare::GreaterThan => cmp == 1,
                OpCompare::LessOrEqualThan => cmp < 1,
                OpCompare::GreaterOrEqualThan => cmp > -1,
                OpCompare::NonEqual => cmp != 0,
            }
        };

        let node_to_calc = |node: &ArrayNode| -> CalcResult {
            match node {
                ArrayNode::Number(n) => CalcResult::Number(*n),
                ArrayNode::Boolean(b) => CalcResult::Boolean(*b),
                ArrayNode::String(s) => CalcResult::String(s.clone()),
                ArrayNode::Error(e) => CalcResult::Error {
                    error: e.clone(),
                    origin: cell,
                    message: String::new(),
                },
                ArrayNode::Empty => CalcResult::EmptyCell,
            }
        };

        match (l, r) {
            (ValueOrArray::Value(lv), ValueOrArray::Value(rv)) => {
                CalcResult::Boolean(apply(&lv, &rv))
            }
            (ValueOrArray::Array(la), ValueOrArray::Value(rv)) => CalcResult::Array(
                la.iter()
                    .map(|row| {
                        row.iter()
                            .map(|n| ArrayNode::Boolean(apply(&node_to_calc(n), &rv)))
                            .collect()
                    })
                    .collect(),
            ),
            (ValueOrArray::Value(lv), ValueOrArray::Array(ra)) => CalcResult::Array(
                ra.iter()
                    .map(|row| {
                        row.iter()
                            .map(|n| ArrayNode::Boolean(apply(&lv, &node_to_calc(n))))
                            .collect()
                    })
                    .collect(),
            ),
            (ValueOrArray::Array(la), ValueOrArray::Array(ra)) => {
                let n1 = la.len();
                let m1 = la.first().map(|r| r.len()).unwrap_or(0);
                let n2 = ra.len();
                let m2 = ra.first().map(|r| r.len()).unwrap_or(0);
                let rows = n1.max(n2);
                let cols = m1.max(m2);
                if let Err(error) = self.room_for_array(rows, cols, cell) {
                    return error;
                }
                let mut array = Vec::with_capacity(rows);
                for ri in 0..rows {
                    let lrow = bcast_idx(n1, ri).and_then(|i| la.get(i));
                    let rrow = bcast_idx(n2, ri).and_then(|i| ra.get(i));
                    let mut data_row = Vec::with_capacity(cols);
                    for ci in 0..cols {
                        let lv = lrow
                            .and_then(|r| bcast_idx(m1, ci).and_then(|j| r.get(j)))
                            .map(node_to_calc);
                        let rv = rrow
                            .and_then(|r| bcast_idx(m2, ci).and_then(|j| r.get(j)))
                            .map(node_to_calc);
                        let node = match (lv, rv) {
                            (Some(lv), Some(rv)) => ArrayNode::Boolean(apply(&lv, &rv)),
                            _ => ArrayNode::Error(Error::VALUE),
                        };
                        data_row.push(node);
                    }
                    array.push(data_row);
                }
                CalcResult::Array(array)
            }
        }
    }
}
