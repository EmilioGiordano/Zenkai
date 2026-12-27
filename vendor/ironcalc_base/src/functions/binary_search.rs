use std::cmp::Ordering;

use crate::{calc_result::CalcResult, expressions::types::CellReferenceIndex, model::Model};

// NOTE: We don't know how Excel exactly implements binary search internally.
// This means that if the values on the lookup range are not in order our results and Excel's will differ

// Each search is told how many items there are and `order`, how the item at an index compares with
// the target, and asks only for the items it compares.

// Assumes values are in ascending order, returns matching index or the largest value smaller than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_or_smaller(
    n: usize,
    mut order: impl FnMut(usize) -> Ordering,
) -> Option<usize> {
    // We apply binary search leftmost for value in the range
    let mut l: usize = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        if order(m) == Ordering::Less {
            l = m + 1;
        } else {
            r = m;
        }
    }
    // Now l points to the leftmost element
    if l < n && order(l) == Ordering::Equal {
        return Some(l);
    }
    // If target is less than the minimum return None
    l.checked_sub(1)
}

// Assumes values are in ascending order, returns matching index or the smaller value larger than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_or_greater(
    n: usize,
    mut order: impl FnMut(usize) -> Ordering,
) -> Option<usize> {
    let mut l: usize = 0;
    let mut r = n;
    while l < r {
        let mut m = (l + r) / 2;
        match order(m) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                while m > 1 && order(m - 1) == Ordering::Equal {
                    m -= 1;
                }
                return Some(m);
            }
        }
    }
    // If target is larger than the maximum return None
    if r == n {
        return None;
    }
    // Now r points to the rightmost element
    Some(r)
}

// Assumes values are in descending order
pub(crate) fn binary_search_descending_or_smaller(
    n: usize,
    mut order: impl FnMut(usize) -> Ordering,
) -> Option<usize> {
    let mut l: usize = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        let mut index = n - m - 1;
        match order(index) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                while index < n - 1 && order(index + 1) == Ordering::Equal {
                    index += 1;
                }
                return Some(index);
            }
        }
    }
    if l == 0 {
        return None;
    }
    Some(n - l)
}

// Assumes values are in descending order, returns matching index or the smaller value larger than target.
// Returns None if target is smaller than the smaller value.
pub(crate) fn binary_search_descending_or_greater(
    n: usize,
    mut order: impl FnMut(usize) -> Ordering,
) -> Option<usize> {
    let mut l: usize = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        let mut index = n - m - 1;
        match order(index) {
            Ordering::Less => {
                l = m + 1;
            }
            Ordering::Greater => {
                r = m;
            }
            Ordering::Equal => {
                while index < n - 1 && order(index + 1) == Ordering::Equal {
                    index += 1;
                }
                return Some(index);
            }
        }
    }
    if r == n {
        return None;
    }
    Some(n - r - 1)
}

/// Old style binary search. `order` is -1, 0 or 1. Returns the index of the matching element or the
/// largest element smaller than the target, and None if the target is smaller than every element.
pub(crate) fn old_binary_search(n: usize, mut order: impl FnMut(usize) -> i32) -> Option<usize> {
    // We apply binary search leftmost for value in the array
    let mut l: usize = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        match order(m) {
            -1 => {
                l = m + 1;
            }
            1 => {
                r = m;
            }
            _ => {
                return Some(m);
            }
        }
    }
    // Now l points to the leftmost element
    l.checked_sub(1)
}

/// Old style binary search in descending order. Returns the index of the last element that is not
/// smaller than the target, and None when there is none.
pub(crate) fn old_binary_search_descending(
    n: usize,
    mut order: impl FnMut(usize) -> i32,
) -> Option<usize> {
    let mut l: usize = 0;
    let mut r = n;
    while l < r {
        let m = (l + r) / 2;
        if order(m) >= 0 {
            l = m + 1;
        } else {
            r = m;
        }
    }
    l.checked_sub(1)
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
