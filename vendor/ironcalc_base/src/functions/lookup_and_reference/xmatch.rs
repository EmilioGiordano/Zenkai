#[cfg(not(target_arch = "wasm32"))]
use regex::Regex;
#[cfg(target_arch = "wasm32")]
use regex_lite::Regex;

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::types::CellReferenceIndex;
use crate::lookup_indexes::{SearchFrom, Vector, Wildcards};
use crate::{
    calc_result::CalcResult, expressions::parser::Node, expressions::token::Error, model::Model,
};

use crate::functions::{
    binary_search::{
        binary_search_descending_or_greater, binary_search_descending_or_smaller,
        binary_search_or_greater, binary_search_or_smaller,
    },
    searched_line::SearchedLine,
    util::{exact_matcher, wildcard_matcher, ValueRef, ValueTest},
};

#[derive(PartialEq, Clone, Copy)]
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

struct Searched {
    // `None` for an array.
    vector: Option<Vector>,
    line: SearchedLine,
    // Its cells before a whole column or row was cut to the used area.
    whole: usize,
}

fn regex_matcher(regex: Regex) -> ValueTest {
    Box::new(move |value: ValueRef<'_>| match value {
        ValueRef::Text(text) => regex.is_match(text),
        ValueRef::Number(number) => regex.is_match(&number.to_string()),
        ValueRef::Boolean(boolean) => regex.is_match(&boolean.to_string()),
        ValueRef::Blank | ValueRef::Other => false,
    })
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

        let lookup_value = self.evaluate_lookup_value(&args[0], cell);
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

        // Those in cells are read after the row or column is.
        let between = super::between_searches(&values);
        // `lookup_array` may be a range reference or an in-formula array constant `{…}`;
        // either way it must be a single row or single column.
        let mut searched = match self.evaluate_node_in_context(&args[1], cell) {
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
                let whole = (right.row - left.row).max(right.column - left.column) + 1;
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
                let vector = if is_col_vec {
                    Vector::down(left, row2 - left.row + 1)
                } else {
                    Vector::across(left, col2 - left.column + 1)
                };
                Searched {
                    vector: Some(vector),
                    line: self.searched_line(vector, between),
                    whole: whole as usize,
                }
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
                let values = rows
                    .iter()
                    .flatten()
                    .map(|node| super::array_node_to_calc_result(node, cell));
                Searched {
                    vector: None,
                    line: SearchedLine::of_values(values.collect()),
                    whole: n_rows.max(n_cols),
                }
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
                .xmatch_position(&values[0], &values[1], &values[2], &mut searched, cell)
                .unwrap_or_else(|error| error)
        })
    }

    fn xmatch_position(
        &mut self,
        lookup_value: &CalcResult,
        match_mode: &CalcResult,
        search_mode: &CalcResult,
        searched: &mut Searched,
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

        let found = match search_mode {
            SearchMode::FirstToLast => {
                self.xmatch_linear(lookup_value, match_mode, SearchFrom::First, searched)
            }
            SearchMode::LastToFirst => {
                self.xmatch_linear(lookup_value, match_mode, SearchFrom::Last, searched)
            }
            SearchMode::BinaryAscending | SearchMode::BinaryDescending => {
                if match_mode == MatchMode::Wildcard || match_mode == MatchMode::Regex {
                    return Err(invalid(
                        "Wildcard/regex match cannot be used with binary search",
                    ));
                }
                let line = &searched.line;
                let order = |index: usize| (*line.value(self, index)).cmp(lookup_value);
                let found = if match_mode == MatchMode::ExactMatchLarger {
                    if search_mode == SearchMode::BinaryAscending {
                        binary_search_or_greater(line.length(), order)
                    } else {
                        binary_search_descending_or_greater(line.length(), order)
                    }
                } else if search_mode == SearchMode::BinaryAscending {
                    binary_search_or_smaller(line.length(), order)
                } else {
                    binary_search_descending_or_smaller(line.length(), order)
                };
                Ok(found.filter(|index| {
                    match_mode != MatchMode::Exact
                        || exact_matcher(lookup_value)(ValueRef::from(&*line.value(self, *index)))
                }))
            }
        };
        match found {
            Ok(Some(index)) => Ok(CalcResult::Number(index as f64 + 1.0)),
            Ok(None) => Ok(CalcResult::new_error(
                Error::NA,
                cell,
                "Not found".to_string(),
            )),
            Err(message) => Err(invalid(message)),
        }
    }

    // The position from the first item or from the last, or why the search is refused.
    fn xmatch_linear(
        &mut self,
        lookup_value: &CalcResult,
        match_mode: MatchMode,
        from: SearchFrom,
        searched: &mut Searched,
    ) -> Result<Option<usize>, &'static str> {
        let line = &mut searched.line;
        let matches = match (match_mode, lookup_value) {
            (MatchMode::ExactMatchSmaller | MatchMode::ExactMatchLarger, _) => {
                let is_larger = match_mode == MatchMode::ExactMatchLarger;
                return Ok(line.neighbour(self, lookup_value, searched.whole, from, is_larger));
            }
            (MatchMode::Exact, _) => {
                let indexed = searched.vector.and_then(|vector| {
                    self.indexed_position(vector, Wildcards::Literal, lookup_value, from)
                });
                if let Some(found) = indexed {
                    return Ok(found);
                }
                exact_matcher(lookup_value)
            }
            (MatchMode::Wildcard, CalcResult::String(text)) => wildcard_matcher(text),
            (MatchMode::Wildcard, _) => exact_matcher(lookup_value),
            (MatchMode::Regex, CalcResult::String(pattern)) => match Regex::new(pattern) {
                Ok(regex) => regex_matcher(regex),
                Err(_) => return Err("Invalid regular expression"),
            },
            // Only a text is a pattern.
            (MatchMode::Regex, _) => return Ok(None),
        };
        Ok(line.position(self, from, &*matches))
    }
}
