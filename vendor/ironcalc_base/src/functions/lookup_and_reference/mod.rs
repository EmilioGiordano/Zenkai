use crate::arithmetic::{BYTES_PER_ELEMENT, MAX_TEXT_ARRAY_BYTES};
use crate::calc_result::Range;
use crate::cast::{calc_result_to_array_node, NumberOrArray};
use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::parser::ArrayNode;
use crate::expressions::types::CellReferenceIndex;
use crate::functions::Function;
use crate::implicit_intersection::implicit_intersection;
use crate::lookup_indexes::{SearchFrom, Vector, Wildcards};
use crate::reference_operand::ReadArgument;
use crate::{
    calc_result::CalcResult, expressions::parser::Node, expressions::token::Error, model::Model,
    utils::ParsedReference,
};

use super::binary_search::{Order, SearchedVector};
use super::one_value::{gives_a_list, may_give_several_areas};
use super::util::{exact_matcher, wildcard_matcher};

mod address_areas;
mod choosecols_chooserows;
mod drop_take;
mod expand;
mod hstack_vstack;
mod tocol_torow;
mod transpose;
mod trimrange;
mod wrapcols_wraprows;
mod xmatch;

/// Converts a single array element into a scalar [`CalcResult`].
pub(crate) fn array_node_to_calc_result(node: &ArrayNode, cell: CellReferenceIndex) -> CalcResult {
    match node {
        ArrayNode::Number(n) => CalcResult::Number(*n),
        ArrayNode::Boolean(b) => CalcResult::Boolean(*b),
        ArrayNode::String(s) => CalcResult::String(s.clone()),
        ArrayNode::Error(e) => CalcResult::Error {
            error: e.clone(),
            origin: cell,
            message: "".to_string(),
        },
        ArrayNode::Empty => CalcResult::EmptyCell,
    }
}

/// A two dimensional table for the LOOKUP family of functions. It abstracts over
/// the two possible sources, a range reference or an in-formula array literal, so
/// the lookup logic can be written once for both.
pub(crate) enum LookupTable {
    Range {
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    },
    Array(Vec<Vec<ArrayNode>>),
}

impl LookupTable {
    pub(crate) fn rows(&self) -> i32 {
        match self {
            LookupTable::Range { left, right } => right.row - left.row + 1,
            LookupTable::Array(array) => array.len() as i32,
        }
    }

    pub(crate) fn columns(&self) -> i32 {
        match self {
            LookupTable::Range { left, right } => right.column - left.column + 1,
            LookupTable::Array(array) => array.first().map_or(0, |row| row.len()) as i32,
        }
    }

    /// Returns the value at the 0-based `(row, column)` offset within the table.
    /// Callers must ensure the offsets are within bounds.
    pub(crate) fn get(
        &self,
        model: &mut Model,
        row: i32,
        column: i32,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match self {
            LookupTable::Range { left, .. } => model.evaluate_cell(CellReferenceIndex {
                sheet: left.sheet,
                row: left.row + row,
                column: left.column + column,
            }),
            LookupTable::Array(array) => {
                array_node_to_calc_result(&array[row as usize][column as usize], cell)
            }
        }
    }

    /// Materializes the first row of the table (the search vector for HLOOKUP).
    pub(crate) fn first_row(&self, model: &mut Model, cell: CellReferenceIndex) -> Vec<CalcResult> {
        (0..self.columns())
            .map(|column| self.get(model, 0, column, cell))
            .collect()
    }

    /// Materializes the first column of the table (the search vector for VLOOKUP).
    pub(crate) fn first_column(
        &self,
        model: &mut Model,
        cell: CellReferenceIndex,
    ) -> Vec<CalcResult> {
        (0..self.rows())
            .map(|row| self.get(model, row, 0, cell))
            .collect()
    }

    /// Finds `lookup_value` in the first column of the table (VLOOKUP) or in its first
    /// row (HLOOKUP), as `lookup_index` does. `vector` keeps the values searched from the
    /// first search that reads them.
    fn find(
        &self,
        model: &mut Model,
        lookup_value: &CalcResult,
        is_sorted: bool,
        lines: Lines,
        vector: &mut Option<SearchedVector>,
        cell: CellReferenceIndex,
    ) -> Option<usize> {
        let lookup_value = blank_as_zero(lookup_value);
        if let (false, LookupTable::Range { left, .. }) = (is_sorted, self) {
            let searched = match lines {
                Lines::Rows => Vector::down(*left, self.rows()),
                Lines::Columns => Vector::across(*left, self.columns()),
            };
            if let Some(found) =
                model.indexed_position(searched, Wildcards::Apply, lookup_value, SearchFrom::First)
            {
                return found;
            }
        }
        let vector = vector.get_or_insert_with(|| {
            SearchedVector::new(match lines {
                Lines::Rows => self.first_column(model, cell),
                Lines::Columns => self.first_row(model, cell),
            })
        });
        lookup_index(lookup_value, vector, is_sorted)
    }
}

/// What a lookup finds: a row of the table, by its first column (VLOOKUP), or a column of it,
/// by its first row (HLOOKUP).
#[derive(Clone, Copy)]
enum Lines {
    Rows,
    Columns,
}

// Unlike XLOOKUP and XMATCH, which find a blank cell, the older lookups look for 0.
fn blank_as_zero(lookup_value: &CalcResult) -> &CalcResult {
    static ZERO: CalcResult = CalcResult::Number(0.0);
    match lookup_value {
        CalcResult::EmptyCell | CalcResult::EmptyArg => &ZERO,
        value => value,
    }
}

/// Finds the 0-based index of `lookup_value` within `search_vector`.
/// When `is_sorted` is true a binary search is used (assuming ascending order)
/// returning the largest value smaller than or equal to the target; otherwise a
/// linear search for an exact match (supporting wildcards for text) is used.
/// Returns `None` when the value is not found.
fn lookup_index(
    lookup_value: &CalcResult,
    search_vector: &mut SearchedVector,
    is_sorted: bool,
) -> Option<usize> {
    if is_sorted {
        search_vector.find_sorted(lookup_value, Order::Ascending)
    } else {
        let result_matches = match lookup_value {
            CalcResult::String(s) => wildcard_matcher(s),
            _ => exact_matcher(lookup_value),
        };
        search_vector.values().iter().position(result_matches)
    }
}

/// Resolves the effective (row, column) indices for INDEX, where `0` means "the
/// whole row/column" (used to spill an entire row, column or array).
///
/// In the two-argument form `INDEX(array, num)` the single index is interpreted
/// based on the shape of the source: for a single-row source it is a column
/// index (all rows), otherwise it is a row index (all columns — i.e. a whole row
/// for a 2-D source, or a single element for a column vector).
fn index_effective_indices(
    num_rows: usize,
    row_num: usize,
    col_num: usize,
    two_arg: bool,
) -> (usize, usize) {
    if two_arg {
        if num_rows == 1 {
            (0, row_num)
        } else {
            (row_num, 0)
        }
    } else {
        (row_num, col_num)
    }
}

/// Extracts the requested cell, row, column or whole array from `arr`.
/// `row_eff`/`col_eff` of `0` select every row/column respectively. A selection
/// that resolves to a single cell is returned as a scalar; otherwise an array.
fn index_from_array(
    model: &mut Model,
    arr: &[Vec<ArrayNode>],
    row_eff: usize,
    col_eff: usize,
    cell: CellReferenceIndex,
) -> CalcResult {
    let num_rows = arr.len();
    let num_cols = arr[0].len();
    if row_eff > num_rows || col_eff > num_cols {
        return CalcResult::Error {
            error: Error::REF,
            origin: cell,
            message: "Wrong reference".to_string(),
        };
    }
    let (row_start, row_end) = if row_eff == 0 {
        (1, num_rows)
    } else {
        (row_eff, row_eff)
    };
    let (col_start, col_end) = if col_eff == 0 {
        (1, num_cols)
    } else {
        (col_eff, col_eff)
    };
    if row_start == row_end && col_start == col_end {
        return array_node_to_calc_result(&arr[row_start - 1][col_start - 1], cell);
    }
    let (rows, columns) = (row_end - row_start + 1, col_end - col_start + 1);
    let mut room = match model.room_for_array(rows, columns, cell) {
        Ok(room) => room,
        Err(error) => return error,
    };
    let mut result = Vec::with_capacity(rows);
    for r in row_start..=row_end {
        let picked = &arr[r - 1][col_start - 1..col_end];
        if !picked.iter().all(|node| room.fits(node)) {
            return model.array_too_large(cell);
        }
        result.push(picked.to_vec());
    }
    CalcResult::Array(result)
}

/// What INDEX gives for one position of `source`: a reference where the source is one.
fn index_in(
    model: &mut Model,
    source: &CalcResult,
    row_num: usize,
    col_num: usize,
    two_arg: bool,
    cell: CellReferenceIndex,
) -> CalcResult {
    match source {
        CalcResult::Range { left, right } => {
            let num_rows = (right.row - left.row + 1) as usize;
            let (row_eff, col_eff) = index_effective_indices(num_rows, row_num, col_num, two_arg);
            let num_cols = (right.column - left.column + 1) as usize;
            if row_eff > num_rows || col_eff > num_cols {
                return CalcResult::Error {
                    error: Error::REF,
                    origin: cell,
                    message: "Wrong reference".to_string(),
                };
            }
            let (row_start, row_end) = if row_eff == 0 {
                (left.row, right.row)
            } else {
                let r = left.row + row_eff as i32 - 1;
                (r, r)
            };
            let (col_start, col_end) = if col_eff == 0 {
                (left.column, right.column)
            } else {
                let c = left.column + col_eff as i32 - 1;
                (c, c)
            };
            CalcResult::Range {
                left: CellReferenceIndex {
                    sheet: left.sheet,
                    row: row_start,
                    column: col_start,
                },
                right: CellReferenceIndex {
                    sheet: left.sheet,
                    row: row_end,
                    column: col_end,
                },
            }
        }
        CalcResult::Array(arr) => {
            if arr.is_empty() || arr[0].is_empty() {
                return CalcResult::Error {
                    error: Error::REF,
                    origin: cell,
                    message: "Empty array".to_string(),
                };
            }
            let (row_eff, col_eff) = index_effective_indices(arr.len(), row_num, col_num, two_arg);
            index_from_array(model, arr, row_eff, col_eff, cell)
        }
        error @ CalcResult::Error { .. } => error.clone(),
        value @ (CalcResult::Number(_) | CalcResult::String(_) | CalcResult::Boolean(_))
            if row_num <= 1 && col_num <= 1 =>
        {
            value.clone()
        }
        _ => CalcResult::Error {
            error: Error::VALUE,
            origin: cell,
            message: "Expecting a Range".to_string(),
        },
    }
}

impl<'a> Model<'a> {
    /// Materializes a value that is expected to be a vector (a single row or a
    /// single column) into a flat list of values. Accepts both range references
    /// and in-formula array literals. Used by the vector-based lookup functions
    /// (MATCH, LOOKUP). Returns the appropriate error `CalcResult` when the value
    /// is not a vector or not a valid source.
    fn as_vector(
        &mut self,
        value: &CalcResult,
        cell: CellReferenceIndex,
    ) -> Result<Vec<CalcResult>, CalcResult> {
        match value {
            CalcResult::Range { left, right } => {
                let is_row_vector = if left.row == right.row {
                    false
                } else if left.column == right.column {
                    true
                } else {
                    return Err(CalcResult::Error {
                        error: Error::ERROR,
                        origin: cell,
                        message: "Argument must be a vector".to_string(),
                    });
                };
                Ok(self.prepare_array(left, right, is_row_vector))
            }
            CalcResult::Array(array) => {
                // An array is a vector if it is a single row or a single column.
                let is_vector = array.len() == 1 || array.iter().all(|row| row.len() == 1);
                if !is_vector {
                    return Err(CalcResult::Error {
                        error: Error::ERROR,
                        origin: cell,
                        message: "Argument must be a vector".to_string(),
                    });
                }
                Ok(array
                    .iter()
                    .flatten()
                    .map(|node| array_node_to_calc_result(node, cell))
                    .collect())
            }
            error @ CalcResult::Error { .. } => Err(error.clone()),
            _ => Err(CalcResult::Error {
                error: Error::NA,
                origin: cell,
                message: "Invalid".to_string(),
            }),
        }
    }

    // What a lookup function looks for, or how: one value, or a range or an array of them.
    pub(crate) fn evaluate_lookup_value(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match self.evaluate_node_in_context(node, cell) {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            value => value,
        }
    }

    // XLOOKUP and XMATCH look for an empty argument as for a blank cell. The older lookups take
    // both as 0.
    pub(crate) fn evaluate_sought_value(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match self.evaluate_lookup_value(node, cell) {
            CalcResult::EmptyArg => CalcResult::EmptyCell,
            value => value,
        }
    }

    // INDEX(array, row_num, [column_num])
    // INDEX(range, row_num, [column_num], [area_num])
    // At the moment IronCalc does not support references with multiple areas,
    // so area_num = 1 (or missing).
    pub(crate) fn fn_index(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        match self.index_reading(args, cell) {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            result => result,
        }
    }

    // One cell as a reference, and the values where there are several positions.
    pub(crate) fn index_reading(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if !(2..=4).contains(&args.len()) {
            return CalcResult::new_args_number_error(cell);
        }
        let positions = self.index_positions(args, cell);
        if positions.iter().any(CalcResult::is_range_or_array) {
            return self.index_per_position(args, positions, cell);
        }
        self.index_at(args, positions, cell)
    }

    // INDEX on a range gives a reference, even to a single cell; `fn_index` reads that
    // cell's value, while SHEET and SHEETS need the reference itself.
    pub(crate) fn index_reference(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        if !(2..=4).contains(&args.len()) {
            return CalcResult::new_args_number_error(cell);
        }
        let positions = self
            .index_positions(args, cell)
            .map(|position| self.single_criterion(position, cell));
        if positions.iter().any(CalcResult::is_range_or_array) {
            return CalcResult::new_error(Error::VALUE, cell, "Expecting one value".to_string());
        }
        self.index_at(args, positions, cell)
    }

    // The row, the column and the area, a missing one as an argument left out.
    fn index_positions(&mut self, args: &[Node], cell: CellReferenceIndex) -> [CalcResult; 3] {
        std::array::from_fn(|index| match args.get(index + 1) {
            Some(node) => {
                let value = self.evaluate_node_in_context(node, cell);
                if gives_a_list(node) {
                    value
                } else {
                    self.single_criterion(value, cell)
                }
            }
            None => CalcResult::EmptyArg,
        })
    }

    // What INDEX picks from: the reference also when it is of one cell, whose value would not do.
    fn index_source(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        match node.without_parentheses() {
            node @ Node::ImplicitIntersection { .. } => self.evaluate_reference_operand(node, cell),
            node => self.evaluate_to_noted_cell(node, cell),
        }
    }

    fn index_at(
        &mut self,
        args: &[Node],
        positions: [CalcResult; 3],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match self.index_numbers(positions, args.len(), cell) {
            Ok((row_num, col_num)) => {
                let source = self.index_source(&args[0], cell);
                index_in(self, &source, row_num, col_num, args.len() == 2, cell)
            }
            Err(error) => error,
        }
    }

    // INDEX(B1:B9,ROW(1:3)) gives one value for each position, and INDEX(A1:B5,{1,2},0) the first
    // of each row, as in Excel.
    fn index_per_position(
        &mut self,
        args: &[Node],
        positions: [CalcResult; 3],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let source = self.index_source(&args[0], cell);
        let num_rows = match &source {
            CalcResult::Range { left, right } => (right.row - left.row + 1) as usize,
            CalcResult::Array(array) => array.len(),
            _ => 1,
        };
        let two_arg = args.len() == 2;
        self.lift_values(positions.into(), cell, |model, elements| {
            let positions =
                std::array::from_fn(|index| array_node_to_calc_result(elements[index], cell));
            let result = match model.index_numbers(positions, args.len(), cell) {
                Ok((row_num, col_num)) => {
                    let (row, column) =
                        index_effective_indices(num_rows, row_num, col_num, two_arg);
                    match index_in(model, &source, row.max(1), column.max(1), false, cell) {
                        CalcResult::Range { left, .. } => model.evaluate_cell(left),
                        result => result,
                    }
                }
                Err(error) => error,
            };
            Ok(calc_result_to_array_node(result))
        })
    }

    fn index_numbers(
        &mut self,
        [row, column, area]: [CalcResult; 3],
        arg_count: usize,
        cell: CellReferenceIndex,
    ) -> Result<(usize, usize), CalcResult> {
        // area_num (4th argument). We only support references with a single area,
        // so anything other than 1 is out of range.
        if arg_count == 4 {
            let area_num = self.cast_to_number(area, cell)?.floor() as i64;
            if area_num < 1 {
                return Err(CalcResult::Error {
                    error: Error::VALUE,
                    origin: cell,
                    message: "Argument must be >= 1".to_string(),
                });
            }
            if area_num != 1 {
                return Err(CalcResult::Error {
                    error: Error::REF,
                    origin: cell,
                    message: "Area out of range".to_string(),
                });
            }
        }
        // A missing or empty argument evaluates to 0, which means "the whole
        // row/column". A negative index is an error.
        let mut numbers = [0; 2];
        for (number, position) in numbers.iter_mut().zip([row, column]) {
            let position = self.cast_to_number(position, cell)?;
            if position < 0.0 {
                return Err(CalcResult::Error {
                    error: Error::VALUE,
                    origin: cell,
                    message: "Argument must be >= 0".to_string(),
                });
            }
            *number = position.floor() as usize;
        }
        Ok((numbers[0], numbers[1]))
    }

    //     MATCH(lookup_value, lookup_array, [match_type])
    // The MATCH function syntax has the following arguments:
    //   * lookup_value    Required. The value that you want to match in lookup_array.
    //                     The lookup_value argument can be a value (number, text, or logical value)
    //                     or a cell reference to a number, text, or logical value.
    //   * lookup_array    Required. The range of cells being searched.
    //   * match_type      Optional. The number -1, 0, or 1.
    //                     The match_type argument specifies how Excel matches lookup_value
    //                     with values in lookup_array. The default value for this argument is 1.
    // NOTE: Please read the caveat above in binary search
    pub(crate) fn fn_match(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() > 3 || args.len() < 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let target = self.evaluate_lookup_value(&args[0], cell);
        if target.is_error() {
            return target;
        }
        let match_type = match args.get(2) {
            Some(node) => self.evaluate_lookup_value(node, cell),
            None => CalcResult::Number(1.0),
        };
        if match_type.is_error() {
            return match_type;
        }
        let match_range = self.evaluate_node_in_context(&args[1], cell);
        let mut vector = None;
        self.per_criteria(vec![target, match_type], cell, |model, values, _| {
            let found =
                model.match_position(&values[0], &values[1], &match_range, &mut vector, cell);
            match found {
                Ok(Some(position)) => CalcResult::Number(position as f64 + 1.0),
                Ok(None) => CalcResult::new_error(Error::NA, cell, "Not found".to_string()),
                Err(error) => error,
            }
        })
    }

    // `vector` keeps the values of `match_range` from the first search that reads them.
    fn match_position(
        &mut self,
        target: &CalcResult,
        match_type: &CalcResult,
        match_range: &CalcResult,
        vector: &mut Option<SearchedVector>,
        cell: CellReferenceIndex,
    ) -> Result<Option<usize>, CalcResult> {
        if target.is_error() {
            return Err(target.clone());
        }
        let match_type = self.cast_to_number(match_type.clone(), cell)? as i32;
        let target = blank_as_zero(target);
        if let (0, CalcResult::Range { left, right }) = (match_type, match_range) {
            let indexed = Vector::from_range(*left, *right).and_then(|vector| {
                self.indexed_position(vector, Wildcards::Apply, target, SearchFrom::First)
            });
            if let Some(found) = indexed {
                return Ok(found);
            }
        }

        // MATCH operates on a vector (a single row or single column). We
        // materialize the second argument, be it a range reference or an array
        // literal, into a flat list of values and then run the search on it.
        let values = match vector {
            Some(values) => values,
            None => vector.insert(SearchedVector::new(self.as_vector(match_range, cell)?)),
        };

        Ok(match match_type {
            -1 => values.find_sorted(target, Order::Descending),
            0 => {
                // We apply linear search
                let result_matches: Box<dyn Fn(&CalcResult) -> bool> =
                    if let CalcResult::String(s) = target {
                        wildcard_matcher(s)
                    } else {
                        exact_matcher(target)
                    };
                values.values().iter().position(result_matches)
            }
            _ => values.find_sorted(target, Order::Ascending),
        })
    }

    /// HLOOKUP(lookup_value, table_array, row_index, [is_sorted])
    /// We look for `lookup_value` in the first row of table array
    /// We return the value in row `row_index` of the same column in `table_array`
    /// `is_sorted` is true by default and assumes that values in first row are ordered
    pub(crate) fn fn_hlookup(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.table_lookup(args, cell, Lines::Columns)
    }

    /// VLOOKUP(lookup_value, table_array, row_index, [is_sorted])
    /// We look for `lookup_value` in the first column of table array
    /// We return the value in column `column_index` of the same row in `table_array`
    /// `is_sorted` is true by default and assumes that values in first column are ordered
    pub(crate) fn fn_vlookup(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.table_lookup(args, cell, Lines::Rows)
    }

    fn table_lookup(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        lines: Lines,
    ) -> CalcResult {
        if args.len() > 4 || args.len() < 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let lookup_value = self.evaluate_lookup_value(&args[0], cell);
        if lookup_value.is_error() {
            return lookup_value;
        }
        let mut index = self.evaluate_lookup_value(&args[2], cell);
        if lookup_value.is_range_or_array() {
            // Deliberate: with several values to look for, Excel reads only the first index of
            // an array, so VLOOKUP({1;4},A1:B4,{1,2},FALSE) gives one column.
            index = self.first_element(index, cell);
        }
        if index.is_error() {
            return index;
        }
        let is_sorted = if args.len() == 4 {
            match self.get_boolean(&args[3], cell) {
                Ok(v) => v,
                Err(s) => return s,
            }
        } else {
            true
        };
        let range = self.evaluate_node_in_context(&args[1], cell);
        let table = match range {
            CalcResult::Range { left, right } => LookupTable::Range { left, right },
            CalcResult::Array(array) => LookupTable::Array(array),
            error @ CalcResult::Error { .. } => return error,
            CalcResult::String(_) => {
                return CalcResult::Error {
                    error: Error::VALUE,
                    origin: cell,
                    message: "Range expected".to_string(),
                }
            }
            _ => {
                return CalcResult::Error {
                    error: Error::NA,
                    origin: cell,
                    message: "Range expected".to_string(),
                }
            }
        };
        let mut vector = None;
        self.per_criteria(vec![lookup_value, index], cell, |model, values, _| {
            if values[0].is_error() {
                return values[0].clone();
            }
            let index = match model.cast_to_number(values[1].clone(), cell) {
                Ok(index) => index.floor() as i32,
                Err(error) => return error,
            };
            let last = match lines {
                Lines::Rows => table.columns(),
                Lines::Columns => table.rows(),
            };
            // `index` is 1-based and must point inside the table
            if index < 1 || index > last {
                return CalcResult::new_error(Error::REF, cell, "Invalid reference".to_string());
            }
            match table.find(model, &values[0], is_sorted, lines, &mut vector, cell) {
                Some(found) => match lines {
                    Lines::Rows => table.get(model, found as i32, index - 1, cell),
                    Lines::Columns => table.get(model, index - 1, found as i32, cell),
                },
                None => CalcResult::new_error(Error::NA, cell, "Not found".to_string()),
            }
        })
    }

    // The value at the top left of a range or an array, and any other value as it is.
    pub(crate) fn first_element(
        &mut self,
        value: CalcResult,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match value {
            CalcResult::Range { left, .. } => self.evaluate_cell(left),
            CalcResult::Array(array) => match array.first().and_then(|row| row.first()) {
                Some(node) => array_node_to_calc_result(node, cell),
                None => CalcResult::new_error(Error::VALUE, cell, "Empty array".to_string()),
            },
            value => value,
        }
    }

    // LOOKUP has two forms:
    //   * Vector form: LOOKUP(lookup_value, lookup_vector, result_vector)
    //     Searches a one-row/one-column `lookup_vector` and returns the value at
    //     the same position in `result_vector`.
    //   * Array form: LOOKUP(lookup_value, array)
    //     If `array` has more columns than rows it searches the first row and
    //     returns from the last row; otherwise it searches the first column and
    //     returns from the last column. (This subsumes the vector case where the
    //     "first" and "last" row/column coincide.)
    // Important: The values being searched must be placed in ascending order:
    // ..., -2, -1, 0, 1, 2, ..., A-Z, FALSE, TRUE;
    // otherwise, LOOKUP might not return the correct value.
    // Uppercase and lowercase text are equivalent.
    // NOTE: Please read the caveat above in binary search
    pub(crate) fn fn_lookup(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() > 3 || args.len() < 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let target = self.evaluate_lookup_value(&args[0], cell);
        if target.is_error() {
            return target;
        }
        // LOOKUP always assumes the values being searched are in ascending order.
        let not_found = || CalcResult::new_error(Error::NA, cell, "Not found".to_string());

        if args.len() == 3 {
            // Vector form: search the lookup vector, return from the result
            // vector at the same position.
            let value = self.evaluate_node_in_context(&args[1], cell);
            let mut lookup_vector = match self.as_vector(&value, cell) {
                Ok(values) => SearchedVector::new(values),
                Err(error) => return error,
            };
            let mut result_vector = None;
            return self.per_criteria(vec![target], cell, |model, targets, _| {
                if targets[0].is_error() {
                    return targets[0].clone();
                }
                let Some(position) = lookup_index(&targets[0], &mut lookup_vector, true) else {
                    return not_found();
                };
                if result_vector.is_none() {
                    let result = model.evaluate_node_in_context(&args[2], cell);
                    result_vector = Some(model.as_vector(&result, cell));
                }
                match &result_vector {
                    Some(Ok(values)) => values.get(position).cloned().unwrap_or_else(not_found),
                    Some(Err(error)) => error.clone(),
                    None => not_found(),
                }
            });
        }

        // Array form (also covers a plain vector, where the first and last
        // row/column coincide).
        let value = self.evaluate_node_in_context(&args[1], cell);
        let table = match value {
            CalcResult::Range { left, right } => LookupTable::Range { left, right },
            CalcResult::Array(array) => LookupTable::Array(array),
            error @ CalcResult::Error { .. } => return error,
            _ => {
                return CalcResult::Error {
                    error: Error::NA,
                    origin: cell,
                    message: "Invalid".to_string(),
                }
            }
        };
        // Search the first row and return from the last row, or the same with columns.
        let lines = if table.columns() > table.rows() {
            Lines::Columns
        } else {
            Lines::Rows
        };
        let mut vector = None;
        self.per_criteria(vec![target], cell, |model, targets, _| {
            if targets[0].is_error() {
                return targets[0].clone();
            }
            match table.find(model, &targets[0], true, lines, &mut vector, cell) {
                Some(found) => match lines {
                    Lines::Rows => table.get(model, found as i32, table.columns() - 1, cell),
                    Lines::Columns => table.get(model, table.rows() - 1, found as i32, cell),
                },
                None => not_found(),
            }
        })
    }

    // What ROW and COLUMN number: the reference they are given, or their own cell.
    fn numbered_reference(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> Result<Range, CalcResult> {
        match args {
            [] => Ok(Range {
                left: cell,
                right: cell,
            }),
            [reference] => self.get_reference(reference, cell),
            _ => Err(CalcResult::new_args_number_error(cell)),
        }
    }

    // ROW([reference])
    // The row of the present cell or of the reference, or one number per row of a taller one
    pub(crate) fn fn_row(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        match self.numbered_reference(args, cell) {
            Ok(Range { left, right }) if left.row == right.row => {
                CalcResult::Number(f64::from(left.row))
            }
            Ok(Range { left, right }) => {
                let rows = left.row.min(right.row)..=left.row.max(right.row);
                CalcResult::Array(
                    rows.map(|row| vec![ArrayNode::Number(f64::from(row))])
                        .collect(),
                )
            }
            Err(error) => error,
        }
    }

    // `@ROW(A:A)` needs only the first number, not a million of them, and `@FORMULATEXT(A:A)`
    // the first formula. None when `node` is none of ROW, COLUMN and FORMULATEXT.
    pub(crate) fn first_of_reference(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Option<CalcResult> {
        let Node::FunctionKind { kind, args } = node.without_parentheses() else {
            return None;
        };
        let first: fn(&Range) -> i32 = match kind {
            Function::Row => |range| range.left.row.min(range.right.row),
            Function::Column => |range| range.left.column.min(range.right.column),
            Function::Formulatext if args.len() == 1 => {
                return Some(match self.formulatext_reference(&args[0], cell) {
                    Ok(range) => self.formula_text(range.left, cell),
                    Err(error) => error,
                });
            }
            _ => return None,
        };
        Some(match self.numbered_reference(args, cell) {
            Ok(range) => CalcResult::Number(f64::from(first(&range))),
            Err(error) => error,
        })
    }

    // Rows and columns of a reference, an array or a scalar, which counts as one cell. A
    // reference is measured without evaluating its cells.
    fn get_dimensions(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<(usize, usize), CalcResult> {
        let measured = match node.without_parentheses() {
            Node::ReferenceKind { .. } => return Ok((1, 1)),
            Node::DefinedNameKind(_)
            | Node::FunctionKind {
                kind: Function::Index,
                ..
            } => self.evaluate_reference_operand(node, cell),
            // One cell for each position.
            node if may_give_several_areas(node) => self.read_first_cells(node, cell),
            _ => self.evaluate_node_in_context(node, cell),
        };
        match measured {
            CalcResult::Range { left, right } => Ok((
                right.row.abs_diff(left.row) as usize + 1,
                right.column.abs_diff(left.column) as usize + 1,
            )),
            CalcResult::Array(array) => Ok((array.len(), array.first().map_or(0, Vec::len))),
            error @ CalcResult::Error { .. } => Err(error),
            CalcResult::Lambda(_) => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expected reference or array".to_string(),
            )),
            CalcResult::Number(_)
            | CalcResult::String(_)
            | CalcResult::Boolean(_)
            | CalcResult::EmptyCell
            | CalcResult::EmptyArg => Ok((1, 1)),
        }
    }

    // ROWS(array)
    // Returns the number of rows in a reference or an array
    pub(crate) fn fn_rows(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        match self.get_dimensions(&args[0], cell) {
            Ok((rows, _)) => CalcResult::Number(rows as f64),
            Err(s) => s,
        }
    }

    // COLUMN([reference])
    // The column of the present cell or of the reference, or one number per column of a wider one
    pub(crate) fn fn_column(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        match self.numbered_reference(args, cell) {
            Ok(Range { left, right }) if left.column == right.column => {
                CalcResult::Number(f64::from(left.column))
            }
            Ok(Range { left, right }) => {
                let columns = left.column.min(right.column)..=left.column.max(right.column);
                CalcResult::Array(vec![columns
                    .map(|column| ArrayNode::Number(f64::from(column)))
                    .collect()])
            }
            Err(error) => error,
        }
    }

    /// CHOOSE(index_num, value1, [value2], ...)
    /// Uses index_num to return a value from the list of value arguments.
    pub(crate) fn fn_choose(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.choose_reading(args, cell, Self::evaluate_node_with_reference)
    }

    pub(crate) fn choose_reading(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        if args.len() < 2 {
            return CalcResult::new_args_number_error(cell);
        }

        // The index argument may be a single number or an array/range. In the array
        // case we broadcast: each index element selects the matching value argument,
        // collapsed to a single scalar (the result has the shape of the index array).
        match self.get_number_or_array(&args[0], cell) {
            Ok(NumberOrArray::Number(index_num)) => {
                let index_num = index_num as usize;
                if index_num < 1 || index_num > (args.len() - 1) {
                    return CalcResult::new_error(Error::VALUE, cell, "Invalid index".to_string());
                }
                read(self, &args[index_num], cell)
            }
            Ok(NumberOrArray::Array(index_array)) => {
                let columns = index_array.first().map_or(0, Vec::len);
                if let Err(error) = self.room_for_array(index_array.len(), columns, cell) {
                    return error;
                }
                let mut result = Vec::with_capacity(index_array.len());
                for index_row in &index_array {
                    let mut row = Vec::with_capacity(index_row.len());
                    for index in index_row {
                        let held = self.live_bytes;
                        let node = self.choose_element(args, index, cell);
                        if self.end_step(held) || !self.has_room_for_text(&node) {
                            return self.array_too_large(cell);
                        }
                        row.push(node);
                    }
                    result.push(row);
                }
                CalcResult::Array(result)
            }
            Err(calc_err) => calc_err,
        }
    }

    /// Selects the CHOOSE value argument for a single index element and collapses
    /// it to one array cell. A chosen range is reduced by implicit intersection.
    fn choose_element(
        &mut self,
        args: &[Node],
        index_node: &ArrayNode,
        cell: CellReferenceIndex,
    ) -> ArrayNode {
        let index_num = match index_node {
            ArrayNode::Number(n) => *n,
            ArrayNode::Boolean(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            ArrayNode::Empty => 0.0,
            ArrayNode::String(s) => match self.cast_number(s) {
                Some(f) => f,
                None => return ArrayNode::Error(Error::VALUE),
            },
            ArrayNode::Error(e) => return ArrayNode::Error(e.clone()),
        } as usize;

        if index_num < 1 || index_num > (args.len() - 1) {
            return ArrayNode::Error(Error::VALUE);
        }

        let value = match self.evaluate_node_with_reference(&args[index_num], cell) {
            CalcResult::Range { left, right } => {
                match implicit_intersection(&cell, &Range { left, right }) {
                    Some(reference) => self.evaluate_cell(reference),
                    None => CalcResult::new_error(Error::VALUE, cell, "Invalid range".to_string()),
                }
            }
            other => other,
        };
        calc_result_to_array_node(value)
    }

    // COLUMNS(range)
    // Returns the number of columns in range
    pub(crate) fn fn_columns(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        match self.get_dimensions(&args[0], cell) {
            Ok((_, columns)) => CalcResult::Number(columns as f64),
            Err(s) => s,
        }
    }

    // What an argument of OFFSET or INDIRECT gives. Deliberate Excel quirk: several positions are
    // only read as one area for each inside a few functions, see `OneValue::Areas`.
    fn one_position(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        let value = match self.evaluate_node_in_context(node, cell) {
            list @ CalcResult::Array(_) if gives_a_list(node) => list,
            value => self.single_criterion(value, cell),
        };
        match value {
            CalcResult::Range { .. } | CalcResult::Array(_) => {
                CalcResult::new_error(Error::VALUE, cell, "Expecting one value".to_string())
            }
            value => value,
        }
    }

    fn offset_number(&mut self, node: &Node, cell: CellReferenceIndex) -> Result<f64, CalcResult> {
        let value = self.one_position(node, cell);
        self.cast_to_number(value, cell)
    }

    // INDIRECT(ref_text, [a1])
    // Returns the reference specified by 'ref_text'.
    pub(crate) fn fn_indirect(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() > 2 || args.is_empty() {
            return CalcResult::new_args_number_error(cell);
        }
        let text = self.one_position(&args[0], cell);
        let s = match self.cast_to_string(text, cell) {
            Ok(s) => s,
            Err(err) => return err,
        };
        let a1 = if args.len() == 2 {
            let a1 = self.one_position(&args[1], cell);
            match self.cast_to_bool(a1, cell) {
                Ok(b) => b,
                Err(err) => return err,
            }
        } else {
            true
        };

        let parsed_reference = if a1 {
            ParsedReference::parse_reference_formula(Some(cell.sheet), &s, self.locale, |name| {
                self.get_sheet_index_by_name(name)
            })
        } else {
            self.parse_reference_r1c1(&s, cell)
        };

        let parsed_reference = match parsed_reference {
            Ok(reference) => reference,
            Err(message) => {
                return CalcResult::Error {
                    error: Error::REF,
                    origin: cell,
                    message,
                };
            }
        };

        match parsed_reference {
            ParsedReference::CellReference(reference) => CalcResult::Range {
                left: reference,
                right: reference,
            },
            ParsedReference::Range(left, right) => CalcResult::Range { left, right },
        }
    }

    fn parse_reference_r1c1(
        &self,
        reference: &str,
        cell: CellReferenceIndex,
    ) -> Result<ParsedReference, String> {
        let (sheet_name, ref_part) = split_r1c1_sheet_prefix(reference)?;
        let sheet = match sheet_name {
            Some(name) => self.get_sheet_index_by_name(&name).ok_or_else(|| {
                format!("Invalid reference. Sheet \"{name}\" could not be found.")
            })?,
            None => cell.sheet,
        };

        if ref_part.is_empty() || ref_part.contains('!') {
            return Err("Invalid R1C1 reference.".to_string());
        }

        let mut parts = ref_part.split(':');
        let first_str = parts
            .next()
            .ok_or_else(|| "Invalid R1C1 reference.".to_string())?;
        let second_opt = parts.next();
        if parts.next().is_some() {
            return Err("Invalid R1C1 reference: too many range separators.".to_string());
        }

        let first = parse_r1c1_part(first_str, cell)?;
        match second_opt {
            None => Ok(match first {
                R1C1Part::Cell(row, column) => {
                    ParsedReference::CellReference(CellReferenceIndex { sheet, row, column })
                }
                R1C1Part::Row(row) => ParsedReference::Range(
                    CellReferenceIndex {
                        sheet,
                        row,
                        column: 1,
                    },
                    CellReferenceIndex {
                        sheet,
                        row,
                        column: LAST_COLUMN,
                    },
                ),
                R1C1Part::Column(column) => ParsedReference::Range(
                    CellReferenceIndex {
                        sheet,
                        row: 1,
                        column,
                    },
                    CellReferenceIndex {
                        sheet,
                        row: LAST_ROW,
                        column,
                    },
                ),
            }),
            Some(second_str) => {
                let second = parse_r1c1_part(second_str, cell)?;
                match (first, second) {
                    (R1C1Part::Cell(r1, c1), R1C1Part::Cell(r2, c2)) => Ok(ParsedReference::Range(
                        CellReferenceIndex {
                            sheet,
                            row: r1.min(r2),
                            column: c1.min(c2),
                        },
                        CellReferenceIndex {
                            sheet,
                            row: r1.max(r2),
                            column: c1.max(c2),
                        },
                    )),
                    (R1C1Part::Row(r1), R1C1Part::Row(r2)) => Ok(ParsedReference::Range(
                        CellReferenceIndex {
                            sheet,
                            row: r1.min(r2),
                            column: 1,
                        },
                        CellReferenceIndex {
                            sheet,
                            row: r1.max(r2),
                            column: LAST_COLUMN,
                        },
                    )),
                    (R1C1Part::Column(c1), R1C1Part::Column(c2)) => Ok(ParsedReference::Range(
                        CellReferenceIndex {
                            sheet,
                            row: 1,
                            column: c1.min(c2),
                        },
                        CellReferenceIndex {
                            sheet,
                            row: LAST_ROW,
                            column: c1.max(c2),
                        },
                    )),
                    _ => Err("Invalid R1C1 range: mismatched reference kinds.".to_string()),
                }
            }
        }
    }

    // OFFSET(reference, rows, cols, [height], [width])
    // Returns a reference to a range that is a specified number of rows and columns from a cell or range of cells.
    // The reference that is returned can be a single cell or a range of cells.
    // You can specify the number of rows and the number of columns to be returned.
    pub(crate) fn fn_offset(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let l = args.len();
        if !(3..=5).contains(&l) {
            return CalcResult::new_args_number_error(cell);
        }
        let reference = match self.get_reference(&args[0], cell) {
            Ok(c) => c,
            Err(s) => return s,
        };
        let rows = match self.offset_number(&args[1], cell) {
            Ok(c) => {
                if c < 0.0 {
                    c.ceil() as i32
                } else {
                    c.floor() as i32
                }
            }
            Err(s) => return s,
        };
        let cols = match self.offset_number(&args[2], cell) {
            Ok(c) => {
                if c < 0.0 {
                    c.ceil() as i32
                } else {
                    c.floor() as i32
                }
            }
            Err(s) => return s,
        };
        let row_start = reference.left.row + rows;
        let column_start = reference.left.column + cols;
        let width;
        let height;
        if l == 4 {
            height = match self.offset_number(&args[3], cell) {
                Ok(c) => {
                    if c < 1.0 {
                        c.ceil() as i32 - 1
                    } else {
                        c.floor() as i32 - 1
                    }
                }
                Err(s) => return s,
            };
            width = reference.right.column - reference.left.column;
        } else if l == 5 {
            height = match self.offset_number(&args[3], cell) {
                Ok(c) => {
                    if c < 1.0 {
                        c.ceil() as i32 - 1
                    } else {
                        c.floor() as i32 - 1
                    }
                }
                Err(s) => return s,
            };
            width = match self.offset_number(&args[4], cell) {
                Ok(c) => {
                    if c < 1.0 {
                        c.ceil() as i32 - 1
                    } else {
                        c.floor() as i32 - 1
                    }
                }
                Err(s) => return s,
            };
        } else {
            width = reference.right.column - reference.left.column;
            height = reference.right.row - reference.left.row;
        }
        // This is what Excel does
        if width == -1 || height == -1 {
            return CalcResult::Error {
                error: Error::REF,
                origin: cell,
                message: "Invalid reference".to_string(),
            };
        }
        // NB: Excel documentation says that negative values of width and height are not valid
        // but in practice they are valid. We follow the documentation and not Excel
        if width < -1 || height < -1 {
            return CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "width and height cannot be negative".to_string(),
            };
        }

        let column_end = column_start + width;
        let row_end = row_start + height;
        if row_start < 1 || row_end > LAST_ROW || column_start < 1 || column_end > LAST_COLUMN {
            return CalcResult::Error {
                error: Error::REF,
                origin: cell,
                message: "Invalid reference".to_string(),
            };
        }
        let left = CellReferenceIndex {
            sheet: reference.left.sheet,
            row: row_start,
            column: column_start,
        };
        let right = CellReferenceIndex {
            sheet: reference.right.sheet,
            row: row_end,
            column: column_end,
        };
        CalcResult::Range { left, right }
    }

    // FORMULATEXT(reference)
    // Returns a formula as a string. Two differences with Excel:
    // - It returns the formula in English
    // - It formats the formula without spaces between elements
    pub(crate) fn fn_formulatext(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let Range { left, right } = match self.formulatext_reference(&args[0], cell) {
            Ok(range) => range,
            Err(error) => return error,
        };
        if left == right {
            return self.formula_text(left, cell);
        }
        let too_large = || {
            CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("Range larger than {MAX_TEXT_ARRAY_BYTES} bytes as an array"),
            )
        };
        let (rows, columns) = (left.row..=right.row, left.column..=right.column);
        let (height, width) = (rows.clone().count(), columns.clone().count());
        let mut bytes = height
            .saturating_mul(width)
            .saturating_mul(BYTES_PER_ELEMENT);
        if bytes > MAX_TEXT_ARRAY_BYTES {
            return too_large();
        }
        let mut formulas = Vec::with_capacity(height);
        for row in rows {
            let mut line = Vec::with_capacity(width);
            for column in columns.clone() {
                line.push(
                    match self.get_english_cell_formula(left.sheet, row, column) {
                        Ok(Some(formula)) => {
                            bytes += formula.len();
                            if bytes > MAX_TEXT_ARRAY_BYTES {
                                return too_large();
                            }
                            ArrayNode::String(formula)
                        }
                        _ => ArrayNode::Error(Error::NA),
                    },
                );
            }
            formulas.push(line);
        }
        CalcResult::Array(formulas)
    }

    fn formulatext_reference(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<Range, CalcResult> {
        let (node, is_intersected) = match node.without_parentheses() {
            Node::ImplicitIntersection { child, .. } => (child.as_ref(), true),
            node => (node, false),
        };
        let (left, right) = match self.reference_or_value(node, cell) {
            CalcResult::Range { left, right } => (left, right),
            error @ CalcResult::Error { .. } => return Err(error),
            _ => {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Argument must be a reference".to_string(),
                ))
            }
        };
        if left.sheet != right.sheet {
            return Err(CalcResult::new_error(
                Error::ERROR,
                cell,
                "3D ranges not supported".to_string(),
            ));
        }
        let range = Range { left, right };
        if !is_intersected {
            return Ok(range);
        }
        match implicit_intersection(&cell, &range) {
            Some(reference) => Ok(Range {
                left: reference,
                right: reference,
            }),
            None => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("Error with Implicit Intersection in cell {cell:?}"),
            )),
        }
    }

    fn formula_text(&self, reference: CellReferenceIndex, cell: CellReferenceIndex) -> CalcResult {
        match self.get_english_cell_formula(reference.sheet, reference.row, reference.column) {
            Ok(Some(formula)) => CalcResult::String(formula),
            _ => CalcResult::new_error(
                Error::NA,
                cell,
                "Reference does not have a formula".to_string(),
            ),
        }
    }
}

enum R1C1Part {
    Cell(i32, i32),
    Row(i32),
    Column(i32),
}

fn split_r1c1_sheet_prefix(reference: &str) -> Result<(Option<String>, &str), String> {
    if let Some(after_quote) = reference.strip_prefix('\'') {
        let mut sheet_name = String::new();
        let mut chars = after_quote.char_indices().peekable();
        while let Some((_, ch)) = chars.next() {
            if ch == '\'' {
                if let Some(&(_, '\'')) = chars.peek() {
                    chars.next();
                    sheet_name.push('\'');
                } else if let Some((bang_idx, '!')) = chars.next() {
                    if sheet_name.is_empty() {
                        return Err("Invalid R1C1 reference: empty sheet name.".to_string());
                    }
                    return Ok((Some(sheet_name), &after_quote[bang_idx + 1..]));
                } else {
                    return Err(
                        "Invalid R1C1 reference: expected '!' after sheet name.".to_string()
                    );
                }
            } else {
                sheet_name.push(ch);
            }
        }
        return Err("Invalid R1C1 reference: unterminated quoted sheet name.".to_string());
    }

    if let Some(bang_idx) = reference.find('!') {
        let sheet_name = &reference[..bang_idx];
        if sheet_name.is_empty() || sheet_name.contains('\'') {
            return Err("Invalid R1C1 reference: invalid sheet name.".to_string());
        }
        return Ok((Some(sheet_name.to_string()), &reference[bang_idx + 1..]));
    }

    Ok((None, reference))
}

fn parse_r1c1_part(part: &str, cell: CellReferenceIndex) -> Result<R1C1Part, String> {
    let bytes = part.as_bytes();
    let Some(&first) = bytes.first() else {
        return Err("Invalid R1C1 reference: empty part.".to_string());
    };

    if first == b'R' || first == b'r' {
        let rest = &part[1..];
        if let Some(c_pos) = rest.find(['C', 'c']) {
            let row = parse_r1c1_coord(&rest[..c_pos], cell.row, LAST_ROW)?;
            let column = parse_r1c1_coord(&rest[c_pos + 1..], cell.column, LAST_COLUMN)?;
            return Ok(R1C1Part::Cell(row, column));
        }
        let row = parse_r1c1_coord(rest, cell.row, LAST_ROW)?;
        return Ok(R1C1Part::Row(row));
    }

    if first == b'C' || first == b'c' {
        let column = parse_r1c1_coord(&part[1..], cell.column, LAST_COLUMN)?;
        return Ok(R1C1Part::Column(column));
    }

    Err(format!("Invalid R1C1 reference: {part}"))
}

fn parse_r1c1_coord(spec: &str, base: i32, max: i32) -> Result<i32, String> {
    let resolved: i64 = if spec.is_empty() {
        i64::from(base)
    } else if let Some(inner) = spec.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if inner.is_empty() {
            return Err("Invalid R1C1 relative offset: empty brackets.".to_string());
        }
        let digits = inner
            .strip_prefix('+')
            .or_else(|| inner.strip_prefix('-'))
            .unwrap_or(inner);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("Invalid R1C1 relative offset: {spec}"));
        }
        let offset = inner
            .parse::<i64>()
            .map_err(|_| format!("Invalid R1C1 relative offset: {spec}"))?;
        i64::from(base)
            .checked_add(offset)
            .ok_or_else(|| "R1C1 coordinate overflow.".to_string())?
    } else {
        if !spec.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("Invalid R1C1 absolute coordinate: {spec}"));
        }
        spec.parse::<i64>()
            .map_err(|_| format!("Invalid R1C1 absolute coordinate: {spec}"))?
    };

    if !(1..=i64::from(max)).contains(&resolved) {
        return Err(format!("R1C1 coordinate out of bounds: {resolved}"));
    }

    i32::try_from(resolved).map_err(|_| "R1C1 coordinate out of range.".to_string())
}
