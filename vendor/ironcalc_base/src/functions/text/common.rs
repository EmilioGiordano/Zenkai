use std::borrow::Cow;

#[cfg(not(target_arch = "wasm32"))]
use regex::Regex;
#[cfg(target_arch = "wasm32")]
use regex_lite::Regex;

use crate::{
    arithmetic::{bcast_idx, BYTES_PER_ELEMENT, MAX_TEXT_ARRAY_BYTES},
    calc_result::CalcResult,
    cast::{array_node_to_string, calc_result_to_array_node, number_text},
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    formatter::format::{format_number_with_date_system, parse_formatted_number},
    functions::{
        lift::{ElementError, ElementResult},
        math_and_trigonometry::array_size::check_array_size,
        text::counting::{
            byte_of_position, counted_length, counted_width, position_of_byte, units_between,
            with_second_units,
        },
        text::util::{lowered_in_place, substitute, text_after, text_before, Case},
        util::from_wildcard_to_regex,
    },
    model::Model,
    number_format::to_precision,
    range_cells::{RangeCells, RangeWalk},
    text_limit::{
        text_length, text_too_long, LimitedText, TextTooLong, MAX_TEXT_LENGTH, TEXT_TOO_LONG,
    },
    types::CompatibilityVersion,
};

/// A LEFT/RIGHT/MID argument: a single scalar value or a 2-D array of values.
/// When any argument is an array (e.g. a SEQUENCE or a multi-cell range) the
/// scalar arguments are broadcast across it and the result is an array.
enum TextArg {
    Scalar(ArrayNode),
    Array(Vec<Vec<ArrayNode>>),
}

impl TextArg {
    /// The (rows, columns) shape of this argument.
    fn dims(&self) -> (usize, usize) {
        match self {
            TextArg::Scalar(_) => (1, 1),
            TextArg::Array(a) => (a.len(), a.first().map(|r| r.len()).unwrap_or(0)),
        }
    }

    /// Returns the element at (`i`, `j`), broadcasting scalars and length-1 dimensions.
    /// A `None` result means the dimensions are incompatible at that position.
    fn elem(&self, i: usize, j: usize) -> Option<&ArrayNode> {
        match self {
            TextArg::Scalar(n) => Some(n),
            TextArg::Array(a) => bcast_idx(a.len(), i)
                .and_then(|ri| a.get(ri))
                .and_then(|row| bcast_idx(row.len(), j).and_then(|cj| row.get(cj))),
        }
    }
}

/// Coerces a single array element to a number for the start/length arguments of
/// LEFT/RIGHT/MID. Booleans and strings are rejected with `#VALUE!`, matching the
/// scalar behaviour of these functions; empties are treated as 0 and errors
/// propagate.
fn text_num_arg(node: &ArrayNode) -> Result<f64, Error> {
    match node {
        ArrayNode::Number(v) => Ok(*v),
        ArrayNode::Empty => Ok(0.0),
        ArrayNode::Error(e) => Err(e.clone()),
        ArrayNode::Boolean(_) | ArrayNode::String(_) => Err(Error::VALUE),
    }
}

// The text of an element, borrowed when it is one: a long text cut from a million times must
// not be copied a million times.
fn element_text(node: &ArrayNode) -> Result<Cow<'_, str>, Error> {
    match node {
        ArrayNode::String(text) => Ok(Cow::Borrowed(text)),
        other => array_node_to_string(other).map(Cow::Owned),
    }
}

fn end_of_chars(text: &str, count: usize) -> usize {
    text.char_indices()
        .nth(count)
        .map_or(text.len(), |(index, _)| index)
}

// A LEFT, RIGHT or MID result and the bytes of text walked to find it, the result included,
// which a broadcast charges to its budget.
struct Cut {
    text: String,
    walked: usize,
}

/// Computes a single LEFT result from one element of each argument.
fn left_element(text: Option<&ArrayNode>, num: Option<&ArrayNode>) -> Result<Cut, Error> {
    let (text, num) = match (text, num) {
        (Some(t), Some(n)) => (t, n),
        // A broadcast hole (incompatible dimensions) yields #N/A, as in Excel.
        _ => return Err(Error::NA),
    };
    let s = element_text(text)?;
    let num = text_num_arg(num)?;
    if num < 0.0 {
        return Err(Error::VALUE);
    }
    let end = end_of_chars(&s, num.floor() as usize);
    Ok(Cut {
        text: s[..end].to_string(),
        walked: end,
    })
}

/// Computes a single RIGHT result from one element of each argument.
fn right_element(text: Option<&ArrayNode>, num: Option<&ArrayNode>) -> Result<Cut, Error> {
    let (text, num) = match (text, num) {
        (Some(t), Some(n)) => (t, n),
        _ => return Err(Error::NA),
    };
    let s = element_text(text)?;
    let num = text_num_arg(num)?;
    if num < 0.0 {
        return Err(Error::VALUE);
    }
    let num_chars = num.floor() as usize;
    let start = match num_chars.checked_sub(1) {
        Some(last) => s
            .char_indices()
            .rev()
            .nth(last)
            .map_or(0, |(index, _)| index),
        None => s.len(),
    };
    Ok(Cut {
        text: s[start..].to_string(),
        walked: s.len() - start,
    })
}

/// Computes a single MID result from one element of each argument.
fn mid_element(
    text: Option<&ArrayNode>,
    start: Option<&ArrayNode>,
    length: Option<&ArrayNode>,
    version: CompatibilityVersion,
) -> Result<Cut, Error> {
    let (text, start, length) = match (text, start, length) {
        (Some(t), Some(s), Some(l)) => (t, s, l),
        _ => return Err(Error::NA),
    };
    let s = element_text(text)?;
    let start = text_num_arg(start)?;
    let length = text_num_arg(length)?;
    if start < 1.0 {
        return Err(Error::VALUE);
    }
    if length < 0.0 {
        return Err(Error::VALUE);
    }
    let before = (start.floor() as usize).saturating_sub(1);
    let count = length.floor() as usize;
    if version == CompatibilityVersion::Version1 {
        let (text, walked) = units_between(&s, before, count);
        return Ok(Cut { text, walked });
    }
    let begin = end_of_chars(&s, before);
    let end = begin + end_of_chars(&s[begin..], count);
    Ok(Cut {
        text: s[begin..end].to_string(),
        walked: end,
    })
}

/// Broadcasts `compute` over the (possibly array) `operands`. When every operand
/// is a scalar the result is a single value; otherwise it is an array whose shape
/// is the element-wise maximum of the operand shapes.
fn broadcast_text(
    cell: CellReferenceIndex,
    operands: &[&TextArg],
    compute: impl Fn(usize, usize) -> Result<Cut, Error>,
) -> CalcResult {
    let mut rows = 1;
    let mut cols = 1;
    let mut largest_operand = 1;
    for operand in operands {
        let (r, c) = operand.dims();
        rows = rows.max(r);
        cols = cols.max(c);
        largest_operand = largest_operand.max(r * c);
    }

    // All scalars: return a single value.
    if rows <= 1 && cols <= 1 {
        return match compute(0, 0) {
            Ok(cut) => CalcResult::String(cut.text),
            Err(e) => CalcResult::new_error(e, cell, String::new()),
        };
    }

    // A row broadcast against a column holds more elements than any operand. It is limited as
    // SEQUENCE is, with the #VALUE! of `&`, as #ERROR! is not an xlsx error value.
    if rows.saturating_mul(cols) > largest_operand {
        if let Some((_, message)) = check_array_size(rows, cols) {
            return CalcResult::new_error(Error::VALUE, cell, message);
        }
    }

    // Even within that size, a long text repeated over a large operand would hold gigabytes,
    // or be walked billions of times, so the result stops at the bytes `&` allows an array,
    // the text walked for each element counted with it, a limit Excel does not have.
    let mut bytes: usize = 0;
    let mut result = Vec::with_capacity(rows);
    for i in 0..rows {
        let mut data_row = Vec::with_capacity(cols);
        for j in 0..cols {
            bytes += BYTES_PER_ELEMENT;
            let node = match compute(i, j) {
                Ok(cut) => {
                    bytes += cut.walked;
                    ArrayNode::String(cut.text)
                }
                Err(error) => ArrayNode::Error(error),
            };
            if bytes > MAX_TEXT_ARRAY_BYTES {
                return CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    format!("Array of texts larger than {MAX_TEXT_ARRAY_BYTES} bytes"),
                );
            }
            data_row.push(node);
        }
        result.push(data_row);
    }
    CalcResult::Array(result)
}

// Where FIND and SEARCH start reading, from 1, or the error of a start outside the text.
fn find_start(
    model: &Model,
    start: Option<&&ArrayNode>,
    text: &str,
) -> Result<usize, ElementError> {
    let start = match start {
        Some(node) => model.element_to_number(node)?.floor(),
        None => 1.0,
    };
    if start < 1.0 {
        return Err(ElementError::new(Error::VALUE, "Start num must be >= 1"));
    }
    let start = start as usize;
    if start > text.len() {
        return Err(ElementError::new(
            Error::VALUE,
            "Start num greater than length",
        ));
    }
    Ok(start)
}

fn found_at(position: Option<i32>) -> ElementResult {
    match position {
        Some(position) => Ok(ArrayNode::Number(f64::from(position))),
        None => Err(ElementError::new(Error::VALUE, "Text not found")),
    }
}

/// Finds the first instance of 'search_for' in text starting at the place start, from 1
fn find(search_for: &str, text: &str, start: usize, version: CompatibilityVersion) -> Option<i32> {
    let mut position = 1;
    for (byte_index, c) in text.char_indices() {
        if position >= start && text[byte_index..].starts_with(search_for) {
            return Some(position as i32);
        }
        position += counted_width(c, version);
    }
    None
}

/// You can use the wildcard characters — the question mark (?) and asterisk (*) — in the find_text argument.
/// * A question mark matches any single character.
/// * An asterisk matches any sequence of characters.
/// * If you want to find an actual question mark or asterisk, type a tilde (~) before the character.
///
/// `re` and `text` are made from texts of [with_second_units].
fn search(re: &Regex, text: &str, start: usize, version: CompatibilityVersion) -> Option<i32> {
    let from = byte_of_position(text, start, version)?;
    let found = from + re.find(&text[from..])?.start();
    Some(position_of_byte(text, found, version) as i32)
}

impl<'a> Model<'a> {
    pub(crate) fn fn_concat(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let mut result = LimitedText::default();
        let held = self.live_bytes;
        for arg in args {
            self.live_bytes = held;
            match self.evaluate_node_in_context(arg, cell) {
                CalcResult::String(value) => result.push(&value),
                // Once the text is too long only an error argument still matters.
                CalcResult::Number(_) if result.is_too_long() => {}
                CalcResult::Number(value) => result.push(&number_text(value)),
                CalcResult::EmptyCell | CalcResult::EmptyArg => {}
                CalcResult::Boolean(value) => result.push(if value { "TRUE" } else { "FALSE" }),
                error @ CalcResult::Error { .. } => return error,
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(
                            Error::VALUE,
                            cell,
                            "Ranges are in different sheets".to_string(),
                        );
                    }
                    let mut cells = match RangeCells::new(self, left, right, cell) {
                        Ok(cells) => cells,
                        Err(error) => return error,
                    };
                    while let Some(reference) = cells.next(self, RangeWalk::Occupied) {
                        match self.evaluate_cell(reference) {
                            CalcResult::String(value) => result.push(&value),
                            CalcResult::Number(_) if result.is_too_long() => {}
                            CalcResult::Number(value) => result.push(&number_text(value)),
                            CalcResult::Boolean(value) => {
                                result.push(if value { "TRUE" } else { "FALSE" })
                            }
                            error @ CalcResult::Error { .. } => return error,
                            CalcResult::EmptyCell | CalcResult::EmptyArg => {}
                            CalcResult::Range { .. } => {}
                            CalcResult::Array(_) | CalcResult::Lambda(_) => {
                                return CalcResult::Error {
                                    error: Error::NIMPL,
                                    origin: cell,
                                    message: "Arrays not supported yet".to_string(),
                                }
                            }
                        }
                    }
                }
                CalcResult::Array(array) => {
                    for node in array.iter().flatten() {
                        match element_text(node) {
                            Ok(text) => result.push(&text),
                            Err(error) => {
                                return CalcResult::new_error(
                                    error,
                                    cell,
                                    "Error in array".to_string(),
                                )
                            }
                        }
                    }
                }
                CalcResult::Lambda(_) => {
                    return CalcResult::Error {
                        error: Error::NIMPL,
                        origin: cell,
                        message: "Arrays not supported yet".to_string(),
                    }
                }
            };
        }
        match result.into_string() {
            Ok(text) => CalcResult::String(text),
            Err(TextTooLong) => text_too_long(cell),
        }
    }
    pub(crate) fn fn_text(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        use crate::expressions::parser::ArrayNode;
        if args.len() != 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let value_result = self.evaluate_node_in_context(&args[0], cell);
        // Normalise a range to an array so both broadcast (spill) the same way.
        let value_result = match value_result {
            CalcResult::Range { left, right } => match self.evaluate_range(left, right, cell) {
                Ok(array) => CalcResult::Array(array),
                Err(error) => return error,
            },
            other => other,
        };
        match value_result {
            CalcResult::Array(arr) => {
                let format_code = match self.get_string(&args[1], cell) {
                    Ok(s) => s,
                    Err(e) => return e,
                };
                let locale = self.locale;
                let date_system = self.workbook.settings.date_system;
                let columns = arr.first().map_or(0, Vec::len);
                let mut room = match self.room_for_array(arr.len(), columns, cell) {
                    Ok(room) => room,
                    Err(error) => return error,
                };
                let mut output = Vec::with_capacity(arr.len());
                for row in arr {
                    let mut data_row = Vec::with_capacity(row.len());
                    for node in row {
                        let out = match node {
                            ArrayNode::Number(f) => {
                                let d = format_number_with_date_system(
                                    f,
                                    &format_code,
                                    locale,
                                    date_system,
                                );
                                if d.error.is_some() {
                                    ArrayNode::Error(Error::VALUE)
                                } else {
                                    ArrayNode::String(d.text)
                                }
                            }
                            ArrayNode::Empty => {
                                let d = format_number_with_date_system(
                                    0.0,
                                    &format_code,
                                    locale,
                                    date_system,
                                );
                                if d.error.is_some() {
                                    ArrayNode::Error(Error::VALUE)
                                } else {
                                    ArrayNode::String(d.text)
                                }
                            }
                            ArrayNode::Boolean(b) => ArrayNode::Boolean(b),
                            ArrayNode::String(s) => ArrayNode::String(s),
                            e @ ArrayNode::Error(_) => e,
                        };
                        if !room.fits(&out) {
                            return self.array_too_large(cell);
                        }
                        data_row.push(out);
                    }
                    output.push(data_row);
                }
                CalcResult::Array(output)
            }
            other => {
                let value = match other {
                    CalcResult::Number(f) => f,
                    CalcResult::String(s) => return CalcResult::String(s),
                    CalcResult::Boolean(b) => return CalcResult::Boolean(b),
                    error @ CalcResult::Error { .. } => return error,
                    CalcResult::Range { .. } => {
                        return CalcResult::Error {
                            error: Error::NIMPL,
                            origin: cell,
                            message: "Implicit Intersection not implemented".to_string(),
                        };
                    }
                    CalcResult::EmptyCell | CalcResult::EmptyArg => 0.0,
                    CalcResult::Array(_) | CalcResult::Lambda(_) => unreachable!(),
                };
                let format_code = match self.get_string(&args[1], cell) {
                    Ok(s) => s,
                    Err(s) => return s,
                };
                let d = format_number_with_date_system(
                    value,
                    &format_code,
                    self.locale,
                    self.workbook.settings.date_system,
                );
                if let Some(_e) = d.error {
                    return CalcResult::Error {
                        error: Error::VALUE,
                        origin: cell,
                        message: "Invalid format code".to_string(),
                    };
                }
                CalcResult::String(d.text)
            }
        }
    }

    /// FIND(find_text, within_text, [start_num])
    ///  * FIND and FINDB are case sensitive and don't allow wildcard characters.
    ///  * If find_text is "" (empty text), FIND matches the first character in the search string (that is, the character numbered start_num or 1).
    ///  * Find_text cannot contain any wildcard characters.
    ///  * If find_text does not appear in within_text, FIND and FINDB return the #VALUE! error value.
    ///  * If start_num is not greater than zero, FIND and FINDB return the #VALUE! error value.
    ///  * If start_num is greater than the length of within_text, FIND and FINDB return the #VALUE! error value.
    ///    NB: FINDB is not implemented. It is the same as FIND function unless locale is a DBCS (Double Byte Character Set)
    pub(crate) fn fn_find(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 2 || args.len() > 3 {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |model, elements| {
            let wanted = element_text(elements[0])?;
            let text = element_text(elements[1])?;
            let start = find_start(model, elements.get(2), &text)?;
            let version = model.workbook.settings.compatibility_version;
            found_at(find(&wanted, &text, start, version))
        })
    }

    /// Same API as FIND but:
    ///  * Allows wildcards
    ///  * It is case insensitive
    ///    SEARCH(find_text, within_text, [start_num])
    pub(crate) fn fn_search(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 2 || args.len() > 3 {
            return CalcResult::new_args_number_error(cell);
        }
        // One pattern looked for in a whole column is compiled once.
        let mut compiled: Option<(String, Option<Regex>)> = None;
        self.lift(args, cell, |model, elements| {
            let wanted = element_text(elements[0])?;
            let text = element_text(elements[1])?;
            let start = find_start(model, elements.get(2), &text)?;
            if !matches!(&compiled, Some((last, _)) if *last == *wanted) {
                // SEARCH is case insensitive
                let lowered = lowered_in_place(&wanted);
                let pattern = from_wildcard_to_regex(&with_second_units(&lowered), false).ok();
                compiled = Some((wanted.into_owned(), pattern));
            }
            let version = model.workbook.settings.compatibility_version;
            let lowered = lowered_in_place(&text);
            let position = compiled
                .as_ref()
                .and_then(|(_, pattern)| pattern.as_ref())
                .and_then(|pattern| search(pattern, &with_second_units(&lowered), start, version));
            found_at(position)
        })
    }

    // LEN, LEFT, RIGHT, MID, LOWER, UPPER, TRIM
    pub(crate) fn fn_len(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let version = self.workbook.settings.compatibility_version;
        self.lengths(args, cell, |text| counted_length(text, version))
    }

    pub(super) fn lengths(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        length: impl Fn(&str) -> usize,
    ) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |_, elements| {
            let text = element_text(elements[0])?;
            Ok(ArrayNode::Number(length(&text) as f64))
        })
    }

    pub(crate) fn fn_trim(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |_, elements| {
            // Excel TRIM operates on the ASCII space (0x20) only: it removes
            // leading and trailing spaces and collapses each internal run of two
            // or more spaces to a single space. It must NOT touch tab (0x09),
            // non-breaking space (0xA0), or any other Unicode whitespace, so we
            // deliberately split on ' ' rather than using `str::trim`.
            let trimmed = element_text(elements[0])?
                .split(' ')
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Ok(ArrayNode::String(trimmed))
        })
    }

    pub(crate) fn fn_lower(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.apply_text_unary(args, cell, |s| s.to_lowercase())
    }

    /// Applies a single-argument string transform element-wise.
    /// A scalar argument yields a single String; a range or array argument yields
    /// an array (which spills, or is consumed element-wise in array contexts such
    /// as SUMPRODUCT). Used by text functions like UPPER and LOWER.
    pub(crate) fn apply_text_unary(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        f: impl Fn(&str) -> String,
    ) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        match self.get_string_or_array(&args[0], cell) {
            Ok(crate::cast::StringOrArray::String(s)) => CalcResult::String(f(&s)),
            Ok(crate::cast::StringOrArray::Array(arr)) => {
                let columns = arr.first().map_or(0, Vec::len);
                let mut room = match self.room_for_array(arr.len(), columns, cell) {
                    Ok(room) => room,
                    Err(error) => return error,
                };
                let mut output = Vec::with_capacity(arr.len());
                for row in &arr {
                    let mut data_row = Vec::with_capacity(row.len());
                    for value in row {
                        let node = match array_node_to_string(value) {
                            Ok(s) => ArrayNode::String(f(&s)),
                            Err(e) => ArrayNode::Error(e),
                        };
                        if !room.fits(&node) {
                            return self.array_too_large(cell);
                        }
                        data_row.push(node);
                    }
                    output.push(data_row);
                }
                CalcResult::Array(output)
            }
            Err(e) => e,
        }
    }

    pub(crate) fn fn_unicode(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |_, elements| {
            match element_text(elements[0])?.chars().next() {
                Some(c) => Ok(ArrayNode::Number(f64::from(u32::from(c)))),
                None => Err(ElementError::new(Error::VALUE, "Empty cell")),
            }
        })
    }

    pub(crate) fn fn_upper(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.apply_text_unary(args, cell, |s| s.to_uppercase())
    }

    /// Evaluates a LEFT/RIGHT/MID argument into a scalar value or a 2-D array of
    /// values. References to a single cell collapse to a scalar; multi-cell ranges
    /// and array literals/spills become arrays that the result is broadcast over.
    fn text_arg(&mut self, node: &Node, cell: CellReferenceIndex) -> Result<TextArg, CalcResult> {
        match self.evaluate_node_in_context(node, cell) {
            err @ CalcResult::Error { .. } => Err(err),
            CalcResult::Range { left, right } => {
                Ok(TextArg::Array(self.evaluate_range(left, right, cell)?))
            }
            CalcResult::Array(a) => Ok(TextArg::Array(a)),
            CalcResult::Lambda(_) => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expecting a value".to_string(),
            )),
            other => Ok(TextArg::Scalar(calc_result_to_array_node(other))),
        }
    }

    pub(crate) fn fn_left(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() > 2 || args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.text_arg(&args[0], cell) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let num = if args.len() == 2 {
            match self.text_arg(&args[1], cell) {
                Ok(o) => o,
                Err(e) => return e,
            }
        } else {
            TextArg::Scalar(ArrayNode::Number(1.0))
        };
        broadcast_text(cell, &[&text, &num], |i, j| {
            left_element(text.elem(i, j), num.elem(i, j))
        })
    }

    pub(crate) fn fn_right(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() > 2 || args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.text_arg(&args[0], cell) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let num = if args.len() == 2 {
            match self.text_arg(&args[1], cell) {
                Ok(o) => o,
                Err(e) => return e,
            }
        } else {
            TextArg::Scalar(ArrayNode::Number(1.0))
        };
        broadcast_text(cell, &[&text, &num], |i, j| {
            right_element(text.elem(i, j), num.elem(i, j))
        })
    }

    pub(crate) fn fn_mid(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.text_arg(&args[0], cell) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let start = match self.text_arg(&args[1], cell) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let length = match self.text_arg(&args[2], cell) {
            Ok(o) => o,
            Err(e) => return e,
        };
        let version = self.workbook.settings.compatibility_version;
        broadcast_text(cell, &[&text, &start, &length], |i, j| {
            mid_element(
                text.elem(i, j),
                start.elem(i, j),
                length.elem(i, j),
                version,
            )
        })
    }

    // REPT(text, number_times)
    pub(crate) fn fn_rept(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(error) => return error,
        };
        let number_times = match self.get_number(&args[1], cell) {
            Ok(f) => f.floor() as i32,
            Err(s) => return s,
        };
        // In i64: an i32 product overflows for a long text, and would let its result past
        // the limit.
        let text_len = text_length(&text) as i64;

        // We normally don't follow Excel's sometimes archaic size's restrictions
        // But this might be a security issue
        if text_len * number_times as i64 > 32767 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "number times too high".to_string(),
            };
        }
        if number_times < 0 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "number times too high".to_string(),
            };
        }
        if number_times == 0 {
            return CalcResult::String("".to_string());
        }
        CalcResult::String(text.repeat(number_times as usize))
    }

    // TEXTAFTER(text, delimiter, [instance_num], [match_mode], [match_end], [if_not_found])
    pub(crate) fn fn_textafter(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if !(2..=6).contains(&arg_count) {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(error) => return error,
        };
        let delimiter = match self.get_string(&args[1], cell) {
            Ok(s) => s,
            Err(error) => return error,
        };
        let instance_num = if arg_count > 2 {
            match self.get_number(&args[2], cell) {
                Ok(f) => f.floor() as i32,
                Err(s) => return s,
            }
        } else {
            1
        };
        let match_mode = if arg_count > 3 {
            match self.get_number(&args[3], cell) {
                Ok(f) => {
                    if f == 0.0 {
                        Case::Sensitive
                    } else {
                        Case::Insensitive
                    }
                }
                Err(s) => return s,
            }
        } else {
            Case::Sensitive
        };

        let match_end = if arg_count > 4 {
            match self.get_number(&args[4], cell) {
                Ok(f) => f,
                Err(s) => return s,
            }
        } else {
            // disabled by default
            // the delimiter is specified in the formula
            0.0
        };
        if instance_num == 0 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "instance_num must be <> 0".to_string(),
            };
        }
        if text_length(&delimiter) > text_length(&text) {
            // so this is fun(!)
            // if the function was provided with two arguments is a #VALUE!
            // if it had more is a #N/A (irrespective of their values)
            if arg_count > 2 {
                return CalcResult::Error {
                    error: Error::VALUE,
                    origin: cell,
                    message: "The delimiter is longer than the text is trying to match".to_string(),
                };
            } else {
                return CalcResult::Error {
                    error: Error::NA,
                    origin: cell,
                    message: "The delimiter is longer than the text is trying to match".to_string(),
                };
            }
        }
        if match_end != 0.0 && match_end != 1.0 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "argument must be 0 or 1".to_string(),
            };
        };
        match text_after(&text, &delimiter, instance_num, match_mode) {
            Some(s) => CalcResult::String(s),
            None => {
                if match_end == 1.0 {
                    if instance_num == 1 {
                        return CalcResult::String("".to_string());
                    } else if instance_num == -1 {
                        return CalcResult::String(text);
                    }
                }
                if arg_count == 6 {
                    // An empty cell is converted to empty string (not 0)
                    match self.evaluate_node_in_context(&args[5], cell) {
                        CalcResult::EmptyCell => CalcResult::String("".to_string()),
                        result => result,
                    }
                } else {
                    CalcResult::Error {
                        error: Error::NA,
                        origin: cell,
                        message: "Value not found".to_string(),
                    }
                }
            }
        }
    }

    pub(crate) fn fn_textbefore(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if !(2..=6).contains(&arg_count) {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(error) => return error,
        };
        let delimiter = match self.get_string(&args[1], cell) {
            Ok(s) => s,
            Err(error) => return error,
        };
        let instance_num = if arg_count > 2 {
            match self.get_number(&args[2], cell) {
                Ok(f) => f.floor() as i32,
                Err(s) => return s,
            }
        } else {
            1
        };
        let match_mode = if arg_count > 3 {
            match self.get_number(&args[3], cell) {
                Ok(f) => {
                    if f == 0.0 {
                        Case::Sensitive
                    } else {
                        Case::Insensitive
                    }
                }
                Err(s) => return s,
            }
        } else {
            Case::Sensitive
        };

        let match_end = if arg_count > 4 {
            match self.get_number(&args[4], cell) {
                Ok(f) => f,
                Err(s) => return s,
            }
        } else {
            // disabled by default
            // the delimiter is specified in the formula
            0.0
        };
        if instance_num == 0 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "instance_num must be <> 0".to_string(),
            };
        }
        if text_length(&delimiter) > text_length(&text) {
            // so this is fun(!)
            // if the function was provided with two arguments is a #VALUE!
            // if it had more is a #N/A (irrespective of their values)
            if arg_count > 2 {
                return CalcResult::Error {
                    error: Error::VALUE,
                    origin: cell,
                    message: "The delimiter is longer than the text is trying to match".to_string(),
                };
            } else {
                return CalcResult::Error {
                    error: Error::NA,
                    origin: cell,
                    message: "The delimiter is longer than the text is trying to match".to_string(),
                };
            }
        }
        if match_end != 0.0 && match_end != 1.0 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "argument must be 0 or 1".to_string(),
            };
        };
        match text_before(&text, &delimiter, instance_num, match_mode) {
            Some(s) => CalcResult::String(s),
            None => {
                if match_end == 1.0 {
                    if instance_num == -1 {
                        return CalcResult::String("".to_string());
                    } else if instance_num == 1 {
                        return CalcResult::String(text);
                    }
                }
                if arg_count == 6 {
                    // An empty cell is converted to empty string (not 0)
                    match self.evaluate_node_in_context(&args[5], cell) {
                        CalcResult::EmptyCell => CalcResult::String("".to_string()),
                        result => result,
                    }
                } else {
                    CalcResult::Error {
                        error: Error::NA,
                        origin: cell,
                        message: "Value not found".to_string(),
                    }
                }
            }
        }
    }

    // TEXTJOIN puts the delimiters of a range or array between the texts in turn.
    fn join_delimiters(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<Vec<String>, CalcResult> {
        let array = match self.evaluate_node_in_context(node, cell) {
            CalcResult::Range { left, right } => self.evaluate_range(left, right, cell)?,
            CalcResult::Array(array) => array,
            value => return Ok(vec![self.cast_to_string(value, cell)?]),
        };
        array
            .iter()
            .flatten()
            .map(|delimiter| {
                array_node_to_string(delimiter)
                    .map_err(|error| CalcResult::new_error(error, cell, String::new()))
            })
            .collect()
    }

    // TEXTJOIN(delimiter, ignore_empty, text1, [text2], …)
    pub(crate) fn fn_textjoin(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if arg_count < 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let delimiters = match self.join_delimiters(&args[0], cell) {
            Ok(delimiters) => delimiters,
            Err(error) => return error,
        };
        let ignore_empty = match self.get_boolean(&args[1], cell) {
            Ok(b) => b,
            Err(error) => return error,
        };
        let has_delimiter = delimiters.iter().any(|delimiter| !delimiter.is_empty());
        let mut joined = LimitedText::default();
        let mut is_first = true;
        let mut next_delimiter = delimiters.iter().cycle();
        let mut join = |joined: &mut LimitedText, value: &str| {
            if !is_first {
                if let Some(delimiter) = next_delimiter.next() {
                    joined.push(delimiter);
                }
            }
            is_first = false;
            joined.push(value);
        };
        // An empty cell adds only a delimiter to the text, and nothing once it is too long.
        let walk = |joined: &LimitedText| {
            if ignore_empty || !has_delimiter || joined.is_too_long() {
                RangeWalk::Occupied
            } else {
                RangeWalk::Every
            }
        };
        let held = self.live_bytes;
        for arg in &args[2..] {
            self.live_bytes = held;
            match self.evaluate_node_in_context(arg, cell) {
                CalcResult::Number(_) if joined.is_too_long() => {}
                CalcResult::Number(value) => join(&mut joined, &number_text(value)),
                CalcResult::Range { left, right } => {
                    if left.sheet != right.sheet {
                        return CalcResult::new_error(
                            Error::VALUE,
                            cell,
                            "Ranges are in different sheets".to_string(),
                        );
                    }
                    let mut cells = match RangeCells::new(self, left, right, cell) {
                        Ok(cells) => cells,
                        Err(error) => return error,
                    };
                    while let Some(reference) = cells.next(self, walk(&joined)) {
                        match self.evaluate_cell(reference) {
                            CalcResult::Number(_) if joined.is_too_long() => {}
                            CalcResult::Number(value) => join(&mut joined, &number_text(value)),
                            CalcResult::String(value) if ignore_empty && value.is_empty() => {}
                            CalcResult::String(value) => join(&mut joined, &value),
                            CalcResult::Boolean(value) => {
                                join(&mut joined, if value { "TRUE" } else { "FALSE" })
                            }
                            CalcResult::EmptyCell if ignore_empty => {}
                            CalcResult::EmptyCell => join(&mut joined, ""),
                            error @ CalcResult::Error { .. } => return error,
                            CalcResult::EmptyArg | CalcResult::Range { .. } => {}
                            CalcResult::Array(_) | CalcResult::Lambda(_) => {
                                return CalcResult::Error {
                                    error: Error::NIMPL,
                                    origin: cell,
                                    message: "Arrays not supported yet".to_string(),
                                }
                            }
                        }
                    }
                }
                error @ CalcResult::Error { .. } => return error,
                // Excel's ignore_empty skips empty texts too, not only empty cells.
                CalcResult::String(value) if ignore_empty && value.is_empty() => {}
                CalcResult::String(value) => join(&mut joined, &value),
                CalcResult::Boolean(value) => {
                    join(&mut joined, if value { "TRUE" } else { "FALSE" })
                }
                CalcResult::EmptyCell if ignore_empty => {}
                CalcResult::EmptyCell => join(&mut joined, ""),
                CalcResult::EmptyArg => {}
                CalcResult::Array(array) => {
                    for node in array.iter().flatten() {
                        match element_text(node) {
                            Ok(text) if ignore_empty && text.is_empty() => {}
                            Ok(text) => join(&mut joined, &text),
                            Err(error) => {
                                return CalcResult::new_error(
                                    error,
                                    cell,
                                    "Error in array".to_string(),
                                )
                            }
                        }
                    }
                }
                CalcResult::Lambda(_) => {
                    return CalcResult::Error {
                        error: Error::NIMPL,
                        origin: cell,
                        message: "Arrays not supported yet".to_string(),
                    }
                }
            };
        }
        match joined.into_string() {
            Ok(text) => CalcResult::String(text),
            Err(TextTooLong) => text_too_long(cell),
        }
    }

    // SUBSTITUTE(text, old_text, new_text, [instance_num])
    pub(crate) fn fn_substitute(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if !(3..=4).contains(&args.len()) {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |model, elements| {
            let text = element_text(elements[0])?;
            let old_text = element_text(elements[1])?;
            let new_text = element_text(elements[2])?;
            let too_long = || ElementError::new(Error::VALUE, TEXT_TOO_LONG);
            let replaced = match elements.get(3) {
                Some(instance) => {
                    let instance = model.element_to_number(instance)?.floor() as i32;
                    if instance < 1 {
                        return Err(ElementError::new(Error::VALUE, "Invalid value"));
                    }
                    if old_text.is_empty() {
                        return Ok(ArrayNode::String(text.into_owned()));
                    }
                    // At most the length of its operands together, so it is measured once built.
                    let replaced = substitute(&text, &old_text, &new_text, instance);
                    if text_length(&replaced) > MAX_TEXT_LENGTH {
                        return Err(too_long());
                    }
                    replaced
                }
                // Without an instance every one is replaced.
                None => {
                    if old_text.is_empty() {
                        return Ok(ArrayNode::String(text.into_owned()));
                    }
                    // Measured before it is built: every occurrence can add the whole of new_text.
                    let occurrences = text.matches(&*old_text).count();
                    let length = (text_length(&text) - occurrences * text_length(&old_text))
                        .saturating_add(occurrences.saturating_mul(text_length(&new_text)));
                    if length > MAX_TEXT_LENGTH {
                        return Err(too_long());
                    }
                    text.replace(&*old_text, &new_text)
                }
            };
            Ok(ArrayNode::String(replaced))
        })
    }
    pub(crate) fn fn_concatenate(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if arg_count == 0 {
            return CalcResult::new_args_number_error(cell);
        }
        let mut result = LimitedText::default();
        let held = self.live_bytes;
        for arg in args {
            self.live_bytes = held;
            let text = match self.get_string(arg, cell) {
                Ok(s) => s,
                Err(error) => return error,
            };
            result.push(&text);
        }
        match result.into_string() {
            Ok(text) => CalcResult::String(text),
            Err(TextTooLong) => text_too_long(cell),
        }
    }

    pub(crate) fn fn_exact(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 2 {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |_, elements| {
            let same = match (elements[0], elements[1]) {
                // In Excel two numbers are the same if they are the same up to 15 digits.
                (ArrayNode::Number(left), ArrayNode::Number(right)) => {
                    to_precision(*left, 15) == to_precision(*right, 15)
                }
                (left, right) => element_text(left)? == element_text(right)?,
            };
            Ok(ArrayNode::Boolean(same))
        })
    }
    // VALUE(text)
    pub(crate) fn fn_value(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        self.lift(args, cell, |model, elements| match elements[0] {
            ArrayNode::String(text) => parse_formatted_number(
                text,
                &["$", "€"],
                model.locale,
                model.workbook.settings.date_system,
            )
            .map(|(value, _)| ArrayNode::Number(value))
            .map_err(|_| ElementError::new(Error::VALUE, "Invalid number")),
            ArrayNode::Number(number) => Ok(ArrayNode::Number(*number)),
            ArrayNode::Boolean(_) => Err(ElementError::new(Error::VALUE, "Invalid number")),
            ArrayNode::Empty => Ok(ArrayNode::Number(0.0)),
            ArrayNode::Error(error) => Err(error.clone().into()),
        })
    }

    pub(crate) fn fn_t(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        // As in Excel, T of a range reads its first cell and T of an array every element.
        let value = self.first_cell_or_value(&args[0], cell);
        self.lift_values(vec![value], cell, |_, elements| match elements[0] {
            ArrayNode::String(text) => Ok(ArrayNode::String(text.clone())),
            ArrayNode::Error(error) => Err(error.clone().into()),
            _ => Ok(ArrayNode::String(String::new())),
        })
    }

    // VALUETOTEXT(value)
    pub(crate) fn fn_valuetotext(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let text = match self.get_string(&args[0], cell) {
            Ok(s) => s,
            Err(error) => match error {
                CalcResult::Error { error, .. } => error.to_string(),
                _ => "".to_string(),
            },
        };
        CalcResult::String(text)
    }
}
