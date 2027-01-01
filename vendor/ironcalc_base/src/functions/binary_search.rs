use std::cmp::Ordering;

use crate::{calc_result::CalcResult, expressions::types::CellReferenceIndex, model::Model};

use super::util::compare_lookup_values;

// NOTE: We don't know how Excel exactly implements binary search internally.
// This means that if the values on the lookup range are not in order our results and Excel's will differ

/// The cells of a row or column that a binary search of XLOOKUP or XMATCH looks at: those `read`,
/// and a `blank` in each one after them up to `whole`. Excel searches all of a whole column or
/// row, which is read only up to its last used cell.
pub(crate) struct SearchedCells<'a, T> {
    pub(crate) read: &'a [T],
    pub(crate) blank: T,
    pub(crate) whole: usize,
}

impl<T: Ord> SearchedCells<'_, T> {
    pub(crate) fn at(&self, index: usize) -> &T {
        self.read.get(index).unwrap_or(&self.blank)
    }

    // The first of the equal cells next to the one at `index`, which is equal to `target`. The
    // cells after those read are all the same, so none of them is visited.
    fn first_equal(&self, target: &T, index: usize) -> usize {
        let mut first = index.min(self.read.len());
        while first > 1 && self.at(first - 1) == target {
            first -= 1;
        }
        first
    }

    // As `first_equal`, for the last one.
    fn last_equal(&self, target: &T, index: usize) -> usize {
        let after = self.read.iter().skip(index);
        let end = index + after.take_while(|value| *value == target).count();
        if end >= self.read.len() && self.blank == *target {
            self.whole - 1
        } else {
            end - 1
        }
    }
}

// Assumes values are in ascending order, returns matching index or the largest value smaller than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_or_smaller<T: Ord>(
    target: &T,
    cells: &SearchedCells<T>,
) -> Option<i32> {
    let mut l = 0;
    let mut r = cells.whole;
    // Deliberate: Excel keeps an equal value it has seen when a blank to its left, larger than
    // anything else, sends the search further left.
    let mut equal = None;
    while l < r {
        let m = (l + r) / 2;
        match cells.at(m).cmp(target) {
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
pub(crate) fn binary_search_or_greater<T: Ord>(
    target: &T,
    cells: &SearchedCells<T>,
) -> Option<i32> {
    let mut l = 0;
    let mut r = cells.whole;
    while l < r {
        let m = (l + r) / 2;
        match cells.at(m).cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                return Some(cells.first_equal(target, m) as i32);
            }
        }
    }
    // If target is larger than the maximum return None
    if r == cells.whole {
        return None;
    }
    // Now r points to the rightmost element
    Some(r as i32)
}

// Assumes values are in descending order
pub(crate) fn binary_search_descending_or_smaller<T: Ord>(
    target: &T,
    cells: &SearchedCells<T>,
) -> Option<i32> {
    let n = cells.whole;
    let mut l = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        let index = n - m - 1;
        match cells.at(index).cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                return Some(cells.last_equal(target, index) as i32);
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
pub(crate) fn binary_search_descending_or_greater<T: Ord>(
    target: &T,
    cells: &SearchedCells<T>,
) -> Option<i32> {
    let n = cells.whole;
    let mut l = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        let index = n - m - 1;
        match cells.at(index).cmp(target) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                return Some(cells.last_equal(target, index) as i32);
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
