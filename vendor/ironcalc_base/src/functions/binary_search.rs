use std::cmp::Ordering;

use crate::{calc_result::CalcResult, expressions::types::CellReferenceIndex, model::Model};

use super::util::compare_lookup_values;

// NOTE: We don't know how Excel exactly implements binary search internally.
// This means that if the values on the lookup range are not in order our results and Excel's will differ

// Assumes values are in ascending order, returns matching index or the largest value smaller than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_or_smaller<T: Ord>(target: &T, array: &[T]) -> Option<i32> {
    let mut l = 0;
    let mut r = array.len();
    // Deliberate: Excel keeps an equal value it has seen when a blank to its left, larger than
    // anything else, sends the search further left.
    let mut equal = None;
    while l < r {
        let m = (l + r) / 2;
        match array[m].cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                equal = Some(m as i32);
                r = m;
            }
        }
    }
    // If target is less than the minimum return None
    if equal.is_some() || l == 0 {
        return equal;
    }
    Some((l - 1) as i32)
}

// Assumes values are in ascending order, returns matching index or the smaller value larger than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_or_greater<T: Ord>(target: &T, array: &[T]) -> Option<i32> {
    let mut l = 0;
    let mut r = array.len();
    while l < r {
        let mut m = (l + r) / 2;
        match &array[m].cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                while m > 1 {
                    if &array[m - 1] == target {
                        m -= 1;
                    } else {
                        break;
                    }
                }
                return Some(m as i32);
            }
        }
    }
    // If target is larger than the maximum return None
    if r == array.len() {
        return None;
    }
    // Now r points to the rightmost element
    Some(r as i32)
}

// Assumes values are in descending order
pub(crate) fn binary_search_descending_or_smaller<T: Ord>(target: &T, array: &[T]) -> Option<i32> {
    let n = array.len();
    let mut l = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        let mut index = n - m - 1;
        match &array[index].cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                while index < n - 1 {
                    if &array[index + 1] == target {
                        index += 1;
                    } else {
                        break;
                    }
                }
                return Some(index as i32);
            }
        }
    }
    if l == 0 {
        return None;
    }
    Some((n - l) as i32)
}

// Assumes values are in descending order, returns matching index or the smaller value larger than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_descending_or_greater<T: Ord>(target: &T, array: &[T]) -> Option<i32> {
    let n = array.len();
    let mut l = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        let mut index = n - m - 1;
        match &array[index].cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                while index < n - 1 {
                    if &array[index + 1] == target {
                        index += 1;
                    } else {
                        break;
                    }
                }
                return Some(index as i32);
            }
        }
    }
    if r == n {
        return None;
    }
    Some((n - r - 1) as i32)
}

impl<'a> Model<'a> {
    /// Returns an array with the list of cell values in the range
    pub(crate) fn prepare_array(
        &mut self,
        left: &CellReferenceIndex,
        right: &CellReferenceIndex,
        is_row_vector: bool,
    ) -> Vec<CalcResult> {
        let n = if is_row_vector {
            right.row - left.row
        } else {
            right.column - left.column
        } + 1;
        let mut result = vec![];
        for index in 0..n {
            let row;
            let column;
            if is_row_vector {
                row = left.row + index;
                column = left.column;
            } else {
                column = left.column + index;
                row = left.row;
            }
            let value = self.evaluate_cell(CellReferenceIndex {
                sheet: left.sheet,
                row,
                column,
            });
            result.push(value);
        }
        result
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Order {
    Ascending,
    Descending,
}

/// The values of the row or column that VLOOKUP, HLOOKUP, LOOKUP and MATCH search.
pub(crate) struct SearchedVector {
    values: Vec<CalcResult>,
    positions: Option<Positions>,
}

/// Where the values of each type are, in order.
#[derive(Default)]
struct Positions {
    numbers: Vec<usize>,
    texts: Vec<usize>,
    booleans: Vec<usize>,
}

impl Positions {
    fn of(values: &[CalcResult]) -> Self {
        let mut positions = Positions::default();
        for (index, value) in values.iter().enumerate() {
            match value {
                CalcResult::Number(_) => positions.numbers.push(index),
                CalcResult::String(_) => positions.texts.push(index),
                CalcResult::Boolean(_) => positions.booleans.push(index),
                _ => {}
            }
        }
        positions
    }
}

impl SearchedVector {
    pub(crate) fn new(values: Vec<CalcResult>) -> Self {
        SearchedVector {
            values,
            positions: None,
        }
    }

    pub(crate) fn values(&self) -> &[CalcResult] {
        &self.values
    }

    /// Binary search for the last value that is not past `target` in the given order. As Excel,
    /// it passes over blanks, errors and values of another type than the target, and finds the
    /// last of equal values that ascend but the first of those that descend.
    pub(crate) fn find_sorted(&mut self, target: &CalcResult, order: Order) -> Option<usize> {
        let zero = CalcResult::Number(0.0);
        let target = match target {
            CalcResult::EmptyCell | CalcResult::EmptyArg => &zero,
            _ => target,
        };
        let positions = self
            .positions
            .get_or_insert_with(|| Positions::of(&self.values));
        let same_type = match target {
            CalcResult::Number(_) => &positions.numbers,
            CalcResult::String(_) => &positions.texts,
            CalcResult::Boolean(_) => &positions.booleans,
            _ => return None,
        };
        let mut found = None;
        let mut first_equal = None;
        let mut l = 0;
        let mut r = self.values.len();
        while l < r {
            let m = (l + r) / 2;
            let next = same_type.partition_point(|&position| position < m);
            let Some(&probed) = same_type.get(next).filter(|&&position| position < r) else {
                r = m;
                continue;
            };
            let compared = compare_lookup_values(&self.values[probed], target);
            match (order, compared) {
                (Order::Ascending, ..=0) | (Order::Descending, 1..) => {
                    found = Some(probed);
                    l = probed + 1;
                }
                (Order::Descending, 0) => {
                    first_equal = Some(probed);
                    r = m;
                }
                _ => r = m,
            }
        }
        first_equal.or(found)
    }
}
