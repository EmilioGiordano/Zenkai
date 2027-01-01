use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::types::CellReferenceIndex;
use crate::lookup_indexes::{SearchFrom, Vector, Wildcards};
use crate::{
    calc_result::CalcResult, expressions::parser::Node, expressions::token::Error, model::Model,
    reference_operand::ReadArgument,
};

use super::{
    binary_search::{
        binary_search_descending_or_greater, binary_search_descending_or_smaller,
        binary_search_or_greater, binary_search_or_smaller, SearchedCells,
    },
    lookup_and_reference::LookupTable,
    util::{compare_neighbours, exact_matcher, neighbour_in_whole, wildcard_matcher},
};

#[derive(PartialEq, Clone, Copy)]
enum SearchMode {
    StartAtFirstItem = 1,
    StartAtLastItem = -1,
    BinarySearchDescending = -2,
    BinarySearchAscending = 2,
}

#[derive(PartialEq, Clone, Copy)]
enum MatchMode {
    ExactMatchSmaller = -1,
    ExactMatch = 0,
    ExactMatchLarger = 1,
    WildcardMatch = 2,
}

// lookup_value in array, match_mode search_mode
fn linear_search(
    lookup_value: &CalcResult,
    array: &[CalcResult],
    search_mode: SearchMode,
    match_mode: MatchMode,
) -> Option<usize> {
    let length = array.len();

    match match_mode {
        MatchMode::ExactMatch => {
            let result_matches = exact_matcher(lookup_value);
            for l in 0..length {
                let index = if search_mode == SearchMode::StartAtFirstItem {
                    l
                } else {
                    length - l - 1
                };

                if result_matches(&array[index]) {
                    return Some(index);
                }
            }
            return None;
        }
        MatchMode::ExactMatchSmaller | MatchMode::ExactMatchLarger => {
            // exact match, if none found return the next smaller/larger item
            let mut found_index = 0;
            let mut approx = None;
            let m_mode = match_mode as i32;
            for l in 0..length {
                let index = if search_mode == SearchMode::StartAtFirstItem {
                    l
                } else {
                    length - l - 1
                };

                let value = &array[index];
                let c = compare_neighbours(value, lookup_value);
                if c == 0 {
                    return Some(index);
                } else if c == m_mode {
                    match approx {
                        None => {
                            approx = Some(value.clone());
                            found_index = index;
                        }
                        Some(ref p) => {
                            if compare_neighbours(p, value) == m_mode {
                                approx = Some(value.clone());
                                found_index = index;
                            }
                        }
                    }
                }
            }
            if approx.is_none() {
                return None;
            } else {
                return Some(found_index);
            }
        }
        MatchMode::WildcardMatch => {
            let result_matches: Box<dyn Fn(&CalcResult) -> bool> =
                if let CalcResult::String(s) = &lookup_value {
                    wildcard_matcher(s)
                } else {
                    exact_matcher(lookup_value)
                };
            for l in 0..length {
                let index = if search_mode == SearchMode::StartAtFirstItem {
                    l
                } else {
                    length - l - 1
                };
                let value = &array[index];
                if result_matches(value) {
                    return Some(index);
                }
            }
        }
    }
    None
}

// The row or column XLOOKUP searches.
struct Searched {
    table: LookupTable,
    is_row_vector: bool,
    // Its cells before a whole column or row was cut to the used area.
    whole: usize,
    // Its values, from the first search that reads them.
    values: Option<Vec<CalcResult>>,
}

impl<'a> Model<'a> {
    // XLOOKUP returns a reference, as INDEX does: the row (or column) of return_array at the
    // match, which spills when it holds more than one cell. An array gives its elements.
    fn xlookup_result(
        &mut self,
        returned: &LookupTable,
        is_row_vector: bool,
        offset: i32,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let (row, column) = if is_row_vector {
            (offset, 0)
        } else {
            (0, offset)
        };
        match returned {
            LookupTable::Range { left, right } => {
                let first = CellReferenceIndex {
                    sheet: left.sheet,
                    row: left.row + row,
                    column: left.column + column,
                };
                let last = if is_row_vector {
                    CellReferenceIndex {
                        row: first.row,
                        ..*right
                    }
                } else {
                    CellReferenceIndex {
                        column: first.column,
                        ..*right
                    }
                };
                CalcResult::Range {
                    left: first,
                    right: last,
                }
            }
            LookupTable::Array(array) => {
                let lines = if is_row_vector {
                    &array[row as usize..=row as usize]
                } else {
                    array.as_slice()
                };
                let columns = if is_row_vector { lines[0].len() } else { 1 };
                if lines.len() == 1 && columns == 1 {
                    return returned.get(self, row, column, cell);
                }
                let mut room = match self.room_for_array(lines.len(), columns, cell) {
                    Ok(room) => room,
                    Err(error) => return error,
                };
                let first = column as usize;
                let mut elements = Vec::with_capacity(lines.len());
                for line in lines {
                    let picked = &line[first..first + columns];
                    if !picked.iter().all(|node| room.fits(node)) {
                        return self.array_too_large(cell);
                    }
                    elements.push(picked.to_vec());
                }
                CalcResult::Array(elements)
            }
        }
    }

    // The position of `lookup_value` in the row or column searched.
    fn xlookup_position(
        &mut self,
        lookup_value: &CalcResult,
        modes: (MatchMode, SearchMode),
        searched: &mut Searched,
        cell: CellReferenceIndex,
    ) -> Result<Option<i32>, CalcResult> {
        let (match_mode, search_mode) = modes;
        let from = match search_mode {
            SearchMode::StartAtFirstItem => Some(SearchFrom::First),
            SearchMode::StartAtLastItem => Some(SearchFrom::Last),
            _ => None,
        };
        if let (Some(from), MatchMode::ExactMatch, LookupTable::Range { left, .. }) =
            (from, match_mode, &searched.table)
        {
            let vector = if searched.is_row_vector {
                Vector::down(*left, searched.table.rows())
            } else {
                Vector::across(*left, searched.table.columns())
            };
            if let Some(found) =
                self.indexed_position(vector, Wildcards::Literal, lookup_value, from)
            {
                return Ok(found.map(|index| index as i32));
            }
        }
        let table = &searched.table;
        let is_row_vector = searched.is_row_vector;
        let values = searched.values.get_or_insert_with(|| {
            if is_row_vector {
                table.first_column(self, cell)
            } else {
                table.first_row(self, cell)
            }
        });
        let array = values.as_slice();
        if let Some(from) = from {
            let found = linear_search(lookup_value, array, search_mode, match_mode);
            let found = match match_mode {
                MatchMode::ExactMatch
                | MatchMode::ExactMatchSmaller
                | MatchMode::ExactMatchLarger => {
                    let is_larger = match_mode == MatchMode::ExactMatchLarger;
                    neighbour_in_whole(lookup_value, array, found, searched.whole, from, is_larger)
                }
                MatchMode::WildcardMatch => found,
            };
            return Ok(found.map(|index| index as i32));
        }
        if match_mode == MatchMode::WildcardMatch {
            return Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Cannot use wildcard in binary search".to_string(),
            ));
        }
        let cells = SearchedCells {
            read: array,
            blank: CalcResult::EmptyCell,
            whole: searched.whole,
        };
        let found = match (search_mode, match_mode) {
            (SearchMode::BinarySearchAscending, MatchMode::ExactMatchLarger) => {
                binary_search_or_greater(lookup_value, &cells)
            }
            (SearchMode::BinarySearchDescending, MatchMode::ExactMatchLarger) => {
                binary_search_descending_or_greater(lookup_value, &cells)
            }
            (SearchMode::BinarySearchDescending, _) => {
                binary_search_descending_or_smaller(lookup_value, &cells)
            }
            _ => binary_search_or_smaller(lookup_value, &cells),
        };
        match (found, match_mode) {
            (Some(index), MatchMode::ExactMatch) => {
                let is_equal = exact_matcher(lookup_value)(cells.at(index as usize));
                Ok(is_equal.then_some(index))
            }
            (found, _) => Ok(found),
        }
    }

    fn xlookup_modes(
        &mut self,
        match_mode: &CalcResult,
        search_mode: &CalcResult,
        cell: CellReferenceIndex,
    ) -> Result<(MatchMode, SearchMode), CalcResult> {
        let unexpected =
            |error: Error| CalcResult::new_error(error, cell, "Unexpected number".to_string());
        let match_mode = match self.cast_to_number(match_mode.clone(), cell)?.floor() as i32 {
            -1 => MatchMode::ExactMatchSmaller,
            1 => MatchMode::ExactMatchLarger,
            0 => MatchMode::ExactMatch,
            2 => MatchMode::WildcardMatch,
            _ => return Err(unexpected(Error::VALUE)),
        };
        let search_mode = match self.cast_to_number(search_mode.clone(), cell)?.floor() as i32 {
            1 => SearchMode::StartAtFirstItem,
            -1 => SearchMode::StartAtLastItem,
            -2 => SearchMode::BinarySearchDescending,
            2 => SearchMode::BinarySearchAscending,
            _ => return Err(unexpected(Error::ERROR)),
        };
        Ok((match_mode, search_mode))
    }

    /// The XLOOKUP function searches a range or an array, and then returns the item corresponding
    /// to the first match it finds. If no match exists, then XLOOKUP can return the closest (approximate) match.
    /// =XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])
    ///
    /// lookup_array must be a column or a row. return_array must have as many rows as a column
    /// lookup_array (as many columns as a row lookup_array), otherwise #VALUE! is returned.
    /// The row (or column) of return_array at the match is returned, and spills when it holds
    /// more than one cell.
    /// [if_not_found]
    /// Where a valid match is not found, return the [if_not_found] text you supply.
    /// If a valid match is not found, and [if_not_found] is missing, #N/A is returned.
    ///
    /// [match_mode]
    /// Specify the match type:
    ///   *  0 - Exact match. If none found, return #N/A. This is the default.
    ///   * -1 - Exact match. If none found, return the next smaller item.
    ///   *  1 - Exact match. If none found, return the next larger item.
    ///   *  2 - A wildcard match where *, ?, and ~ have special meaning.
    ///
    /// [search_mode]
    /// Specify the search mode to use:
    ///   *  1 - Perform a search starting at the first item. This is the default.
    ///   * -1 - Perform a reverse search starting at the last item.
    ///   *  2 - Perform a binary search that relies on lookup_array being sorted
    ///      in ascending order. If not sorted, invalid results will be returned.
    ///   * -2 - Perform a binary search that relies on lookup_array being sorted
    ///     in descending order. If not sorted, invalid results will be returned.
    pub(crate) fn fn_xlookup(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        match self.xlookup_reading(args, cell, Self::evaluate_node_in_context) {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            result => result,
        }
    }

    // What it finds in a range is given as a reference, one cell too.
    pub(crate) fn xlookup_reading(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        if args.len() < 3 || args.len() > 6 {
            return CalcResult::new_args_number_error(cell);
        }
        let lookup_value = self.evaluate_sought_value(&args[0], cell);
        if lookup_value.is_error() {
            return lookup_value;
        }
        // Get optional arguments
        let default = || CalcResult::new_error(Error::NA, cell, "Not found".to_string());
        let if_not_found = match args.get(3) {
            Some(node) => match read(self, node, cell) {
                CalcResult::EmptyArg => default(),
                value => value,
            },
            None => default(),
        };
        let mut values = vec![lookup_value];
        for (position, default) in [(4, 0.0), (5, 1.0)] {
            let mode = match args.get(position) {
                Some(node) => self.evaluate_lookup_value(node, cell),
                None => CalcResult::Number(default),
            };
            if mode.is_error() {
                return mode;
            }
            values.push(mode);
        }
        let (mut searched, returned) = match self.xlookup_arrays(&args[1], &args[2], cell) {
            Ok(arrays) => arrays,
            Err(error) => return error,
        };

        let is_one_lookup = !values.iter().any(CalcResult::is_range_or_array);
        if !is_one_lookup {
            values.push(if_not_found.clone());
        }
        self.per_criteria(values, cell, |model, values, _| {
            if values[0].is_error() {
                return values[0].clone();
            }
            let found = model
                .xlookup_modes(&values[1], &values[2], cell)
                .and_then(|modes| model.xlookup_position(&values[0], modes, &mut searched, cell));
            match found {
                Ok(Some(offset)) => {
                    let result =
                        model.xlookup_result(&returned, searched.is_row_vector, offset, cell);
                    if is_one_lookup {
                        result
                    } else {
                        // Deliberate: with several lookups Excel gives one value for each, the
                        // first of its row of return_array.
                        model.first_element(result, cell)
                    }
                }
                Ok(None) => values.get(3).unwrap_or(&if_not_found).clone(),
                Err(error) => error,
            }
        })
    }

    // lookup_array, cut to the used area when it is a whole column or row, and return_array.
    fn xlookup_arrays(
        &mut self,
        lookup_array: &Node,
        return_array: &Node,
        cell: CellReferenceIndex,
    ) -> Result<(Searched, LookupTable), CalcResult> {
        let table = match self.evaluate_node_in_context(lookup_array, cell) {
            CalcResult::Range { left, right } => LookupTable::Range { left, right },
            CalcResult::Array(array) => LookupTable::Array(array),
            error @ CalcResult::Error { .. } => return Err(error),
            _ => {
                return Err(CalcResult::new_error(
                    Error::NA,
                    cell,
                    "Range expected".to_string(),
                ))
            }
        };
        if table.rows() != 1 && table.columns() != 1 {
            return Err(CalcResult::new_error(
                Error::ERROR,
                cell,
                "Second argument must be a vector".to_string(),
            ));
        }
        let returned = match self.evaluate_node_in_context(return_array, cell) {
            CalcResult::Range { left, right } => LookupTable::Range { left, right },
            CalcResult::Array(array) => LookupTable::Array(array),
            error @ CalcResult::Error { .. } => return Err(error),
            _ => {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Range expected".to_string(),
                ))
            }
        };
        // A one-cell lookup_array is read down when return_array is one row tall, so a table
        // with one row gives that row.
        let is_row_vector = if table.rows() == 1 && table.columns() == 1 {
            returned.rows() == 1
        } else {
            table.rows() != 1
        };
        let same_length = if is_row_vector {
            returned.rows() == table.rows()
        } else {
            returned.columns() == table.columns()
        };
        if !same_length {
            return Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Arrays must be of the same size".to_string(),
            ));
        }
        let whole = table.rows().max(table.columns()) as usize;
        let table = match table {
            LookupTable::Range { left, mut right } => {
                let is_whole_column = left.row == 1 && right.row == LAST_ROW;
                let is_whole_row = left.column == 1 && right.column == LAST_COLUMN;
                let invalid_sheet = |_: String| {
                    CalcResult::new_error(
                        Error::ERROR,
                        cell,
                        format!("Invalid worksheet index: '{}'", left.sheet),
                    )
                };
                if is_whole_column {
                    right.row = self.last_used_row(left.sheet).map_err(invalid_sheet)?;
                }
                if is_whole_row {
                    let worksheet = self.workbook.worksheet(left.sheet);
                    right.column = worksheet.map_err(invalid_sheet)?.dimension().max_column;
                }
                LookupTable::Range { left, right }
            }
            array => array,
        };
        let searched = Searched {
            table,
            is_row_vector,
            whole,
            values: None,
        };
        Ok((searched, returned))
    }
}
