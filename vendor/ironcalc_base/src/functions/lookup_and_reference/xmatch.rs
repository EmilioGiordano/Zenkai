#[cfg(not(target_arch = "wasm32"))]
use regex::Regex;
#[cfg(target_arch = "wasm32")]
use regex_lite::Regex;

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::types::CellReferenceIndex;
use crate::lookup_indexes::SearchFrom;
use crate::{
    calc_result::CalcResult, expressions::parser::Node, expressions::token::Error, model::Model,
};

use crate::functions::{
    binary_search::{
        binary_search_descending_or_greater, binary_search_descending_or_smaller,
        binary_search_or_greater, binary_search_or_smaller, SearchedCells,
    },
    util::{compare_neighbours, exact_matcher, neighbour_in_whole, wildcard_matcher},
};

#[derive(PartialEq)]
enum SearchMode {
    FirstToLast = 1,
    LastToFirst = -1,
    BinaryAscending = 2,
    BinaryDescending = -2,
}

#[derive(PartialEq, Clone, Copy)]
enum MatchMode {
    ExactMatchSmaller = -1,
    Exact = 0,
    ExactMatchLarger = 1,
    Wildcard = 2,
    Regex = 3,
}

/// Searches `array` for `lookup_value` and returns the 0-based index of the match,
/// or `None` if not found.
fn linear_search(
    lookup_value: &CalcResult,
    array: &[CalcResult],
    search_mode: &SearchMode,
    match_mode: MatchMode,
) -> Option<usize> {
    let len = array.len();

    let item = |i: usize| -> usize {
        if *search_mode == SearchMode::FirstToLast {
            i
        } else {
            len - i - 1
        }
    };

    match match_mode {
        MatchMode::Exact => {
            let matches = exact_matcher(lookup_value);
            for i in 0..len {
                let idx = item(i);
                if matches(&array[idx]) {
                    return Some(idx);
                }
            }
            None
        }
        MatchMode::ExactMatchSmaller | MatchMode::ExactMatchLarger => {
            let m = match_mode as i32;
            let mut best_idx = None;
            let mut best_val: Option<CalcResult> = None;
            for i in 0..len {
                let idx = item(i);
                let v = &array[idx];
                let c = compare_neighbours(v, lookup_value);
                if c == 0 {
                    return Some(idx);
                } else if c == m {
                    match &best_val {
                        None => {
                            best_val = Some(v.clone());
                            best_idx = Some(idx);
                        }
                        Some(p) => {
                            if compare_neighbours(p, v) == m {
                                best_val = Some(v.clone());
                                best_idx = Some(idx);
                            }
                        }
                    }
                }
            }
            best_idx
        }
        MatchMode::Wildcard => {
            let matches: Box<dyn Fn(&CalcResult) -> bool> =
                if let CalcResult::String(s) = lookup_value {
                    wildcard_matcher(s)
                } else {
                    exact_matcher(lookup_value)
                };
            for i in 0..len {
                let idx = item(i);
                if matches(&array[idx]) {
                    return Some(idx);
                }
            }
            None
        }
        MatchMode::Regex => {
            let pattern = match lookup_value {
                CalcResult::String(s) => s.as_str(),
                _ => return None,
            };
            let re = match Regex::new(pattern) {
                Ok(r) => r,
                Err(_) => return None,
            };
            for i in 0..len {
                let idx = item(i);
                let text = match &array[idx] {
                    CalcResult::String(s) => s.clone(),
                    CalcResult::Number(n) => n.to_string(),
                    CalcResult::Boolean(b) => b.to_string(),
                    _ => continue,
                };
                if re.is_match(&text) {
                    return Some(idx);
                }
            }
            None
        }
    }
}

impl<'a> Model<'a> {
    /// `=XMATCH(lookup_value, lookup_array, [match_mode], [search_mode])`
    ///
    /// Returns the relative position (1-based) of an item in a row or column array.
    ///
    /// match_mode:
    ///   *  0 – exact match (default)
    ///   * -1 – exact match or next smaller
    ///   *  1 – exact match or next larger
    ///   *  2 – wildcard match (* ? ~)
    ///
    /// search_mode:
    ///   *  1 – first to last (default)
    ///   * -1 – last to first
    ///   *  2 – binary search ascending
    ///   * -2 – binary search descending
    pub(crate) fn fn_xmatch(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 2 || args.len() > 4 {
            return CalcResult::new_args_number_error(cell);
        }

        let lookup_value = self.evaluate_sought_value(&args[0], cell);
        if lookup_value.is_error() {
            return lookup_value;
        }
        let mut values = vec![lookup_value];
        for (position, default) in [(2, 0.0), (3, 1.0)] {
            let mode = match args.get(position) {
                Some(node) => self.evaluate_lookup_value(node, cell),
                None => CalcResult::Number(default),
            };
            if mode.is_error() {
                return mode;
            }
            values.push(mode);
        }

        // Materialise `lookup_array` into a one-dimensional vector of values.
        // It may be a range reference or an in-formula array constant `{…}`;
        // either way it must be a single row or single column.
        // Its cells before a whole column or row is cut to the used area.
        let whole: i32;
        let array: Vec<CalcResult> = match self.evaluate_node_in_context(&args[1], cell) {
            CalcResult::Range { left, right } => {
                let is_col_vec = left.column == right.column;
                let is_row_vec = left.row == right.row;
                if !is_col_vec && !is_row_vec {
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "lookup_array must be a single row or column".to_string(),
                    );
                }

                // Honour entire-column/row references: clamp to worksheet used range.
                whole = (right.row - left.row).max(right.column - left.column) + 1;
                let mut row2 = right.row;
                let mut col2 = right.column;
                if left.row == 1 && row2 == LAST_ROW {
                    row2 = match self.last_used_row(left.sheet) {
                        Ok(row) => row,
                        Err(_) => {
                            return CalcResult::new_error(
                                Error::ERROR,
                                cell,
                                format!("Invalid worksheet index: '{}'", left.sheet),
                            )
                        }
                    };
                }
                if left.column == 1 && col2 == LAST_COLUMN {
                    col2 = match self.workbook.worksheet(left.sheet) {
                        Ok(s) => s.dimension().max_column,
                        Err(_) => {
                            return CalcResult::new_error(
                                Error::ERROR,
                                cell,
                                format!("Invalid worksheet index: '{}'", left.sheet),
                            )
                        }
                    };
                }
                let right = CellReferenceIndex {
                    sheet: right.sheet,
                    row: row2,
                    column: col2,
                };
                self.prepare_array(&left, &right, is_col_vec)
            }
            CalcResult::Array(rows) => {
                // An array constant must be a single row or single column.
                let n_rows = rows.len();
                let n_cols = rows.first().map(|r| r.len()).unwrap_or(0);
                let is_row_vec = n_rows == 1;
                let is_col_vec = n_cols == 1;
                if n_rows == 0 || n_cols == 0 || (!is_row_vec && !is_col_vec) {
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        "lookup_array must be a single row or column".to_string(),
                    );
                }
                whole = n_rows.max(n_cols) as i32;
                rows.iter()
                    .flatten()
                    .map(|node| super::array_node_to_calc_result(node, cell))
                    .collect()
            }
            error @ CalcResult::Error { .. } => return error,
            _ => {
                return CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "lookup_array must be a range or array".to_string(),
                )
            }
        };

        self.per_criteria(values, cell, |model, values, _| {
            model
                .xmatch_position(
                    &values[0],
                    &values[1],
                    &values[2],
                    &array,
                    whole as usize,
                    cell,
                )
                .unwrap_or_else(|error| error)
        })
    }

    fn xmatch_position(
        &mut self,
        lookup_value: &CalcResult,
        match_mode: &CalcResult,
        search_mode: &CalcResult,
        array: &[CalcResult],
        whole: usize,
        cell: CellReferenceIndex,
    ) -> Result<CalcResult, CalcResult> {
        if lookup_value.is_error() {
            return Err(lookup_value.clone());
        }
        let invalid =
            |message: &str| CalcResult::new_error(Error::VALUE, cell, message.to_string());
        let match_mode = match self.cast_to_number(match_mode.clone(), cell)?.floor() as i32 {
            -1 => MatchMode::ExactMatchSmaller,
            0 => MatchMode::Exact,
            1 => MatchMode::ExactMatchLarger,
            2 => MatchMode::Wildcard,
            3 => MatchMode::Regex,
            _ => return Err(invalid("Invalid match_mode")),
        };
        let search_mode = match self.cast_to_number(search_mode.clone(), cell)?.floor() as i32 {
            1 => SearchMode::FirstToLast,
            -1 => SearchMode::LastToFirst,
            2 => SearchMode::BinaryAscending,
            -2 => SearchMode::BinaryDescending,
            _ => return Err(invalid("Invalid search_mode")),
        };

        Ok(match search_mode {
            SearchMode::FirstToLast | SearchMode::LastToFirst => {
                if match_mode == MatchMode::Regex {
                    if let CalcResult::String(pat) = lookup_value {
                        if Regex::new(pat).is_err() {
                            return Err(invalid("Invalid regular expression"));
                        }
                    }
                }
                let found = linear_search(lookup_value, array, &search_mode, match_mode);
                let from = if search_mode == SearchMode::FirstToLast {
                    SearchFrom::First
                } else {
                    SearchFrom::Last
                };
                let found = match match_mode {
                    MatchMode::Exact
                    | MatchMode::ExactMatchSmaller
                    | MatchMode::ExactMatchLarger => {
                        let is_larger = match_mode == MatchMode::ExactMatchLarger;
                        neighbour_in_whole(lookup_value, array, found, whole, from, is_larger)
                    }
                    MatchMode::Wildcard | MatchMode::Regex => found,
                };
                match found {
                    Some(idx) => CalcResult::Number(idx as f64 + 1.0),
                    None => CalcResult::new_error(Error::NA, cell, "Not found".to_string()),
                }
            }
            SearchMode::BinaryAscending | SearchMode::BinaryDescending => {
                if match_mode == MatchMode::Wildcard || match_mode == MatchMode::Regex {
                    return Err(invalid(
                        "Wildcard/regex match cannot be used with binary search",
                    ));
                }
                let cells = SearchedCells {
                    read: array,
                    blank: CalcResult::EmptyCell,
                    whole,
                };
                let idx_opt = if match_mode == MatchMode::ExactMatchLarger {
                    if search_mode == SearchMode::BinaryAscending {
                        binary_search_or_greater(lookup_value, &cells)
                    } else {
                        binary_search_descending_or_greater(lookup_value, &cells)
                    }
                } else if search_mode == SearchMode::BinaryAscending {
                    binary_search_or_smaller(lookup_value, &cells)
                } else {
                    binary_search_descending_or_smaller(lookup_value, &cells)
                };

                match idx_opt {
                    None => CalcResult::new_error(Error::NA, cell, "Not found".to_string()),
                    Some(l) => {
                        if match_mode == MatchMode::Exact {
                            let v = cells.at(l as usize);
                            if !exact_matcher(lookup_value)(v) {
                                return Ok(CalcResult::new_error(
                                    Error::NA,
                                    cell,
                                    "Not found".to_string(),
                                ));
                            }
                        }
                        CalcResult::Number(l as f64 + 1.0)
                    }
                }
            }
        })
    }
}
