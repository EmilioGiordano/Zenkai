use std::cell::Cell;
use std::cmp::Ordering;

use crate::functions::binary_search::*;

const LAST_ROW: usize = 1_048_576;
const BLANK: i32 = i32::MAX;

fn all_read(read: &[i32]) -> SearchedCells<'_, i32> {
    SearchedCells {
        read,
        blank: BLANK,
        whole: read.len(),
    }
}

#[test]
fn test_binary_search() {
    let t = all_read(&[1, 2, 3, 40, 55, 155]);
    assert_eq!(binary_search_or_smaller(&40, &t), Some(3));
    assert_eq!(binary_search_or_greater(&40, &t), Some(3));
    assert_eq!(binary_search_or_smaller(&45, &t), Some(3));
    assert_eq!(binary_search_or_greater(&45, &t), Some(4));
}

#[test]
fn test_binary_search_descending() {
    let t = all_read(&[100, 33, 23, 14, 5, -155]);
    assert_eq!(binary_search_descending_or_smaller(&23, &t), Some(2));
    assert_eq!(binary_search_descending_or_greater(&23, &t), Some(2));
    assert_eq!(binary_search_descending_or_smaller(&25, &t), Some(2));
    assert_eq!(binary_search_descending_or_greater(&25, &t), Some(1));
}

#[test]
fn test_binary_search_multiple() {
    let t = all_read(&[1, 2, 3, 40, 40, 40, 40, 55, 155]);
    assert_eq!(binary_search_or_smaller(&40, &t), Some(3));
    assert_eq!(binary_search_or_smaller(&39, &t), Some(2));
    assert_eq!(binary_search_or_greater(&40, &t), Some(3));
    assert_eq!(binary_search_or_greater(&41, &t), Some(7));
}

fn searches<T: Ord>(target: &T, cells: &SearchedCells<T>) -> [Option<i32>; 4] {
    [
        binary_search_or_smaller(target, cells),
        binary_search_or_greater(target, cells),
        binary_search_descending_or_smaller(target, cells),
        binary_search_descending_or_greater(target, cells),
    ]
}

// Every line of up to four cells that hold 1, 2, 3 or a blank, sorted or not.
#[test]
fn cells_not_read_count_as_blanks() {
    for length in 1..=4 {
        for line in 0..4_usize.pow(length) {
            let value = |cell| [1, 2, 3, BLANK][line / 4_usize.pow(cell) % 4];
            let read: Vec<i32> = (0..length).map(value).collect();
            for whole in read.len()..read.len() + 6 {
                let mut written = read.clone();
                written.resize(whole, BLANK);
                let cut = SearchedCells {
                    read: &read,
                    blank: BLANK,
                    whole,
                };
                for target in [0, 1, 2, 3, 4, BLANK] {
                    let expected = searches(&target, &all_read(&written));
                    let found = searches(&target, &cut);
                    assert_eq!(found, expected, "{target} in {read:?} up to {whole}");
                }
            }
        }
    }
}

struct Counted<'a> {
    value: i32,
    comparisons: &'a Cell<u32>,
}

impl Ord for Counted<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.comparisons.set(self.comparisons.get() + 1);
        self.value.cmp(&other.value)
    }
}

impl PartialOrd for Counted<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Counted<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Counted<'_> {}

#[test]
fn a_whole_column_is_searched_without_walking_it() {
    let comparisons = Cell::new(0);
    let counted = |value| Counted {
        value,
        comparisons: &comparisons,
    };
    for descends in [false, true] {
        let mut read: Vec<Counted> = (1..=10).map(counted).collect();
        if descends {
            read.reverse();
        }
        let cells = SearchedCells {
            read: &read,
            blank: counted(BLANK),
            whole: LAST_ROW,
        };
        for target in [0, 5, 11, BLANK] {
            comparisons.set(0);
            searches(&counted(target), &cells);
            // Each of the four halves 2^20 cells, and may look at some of the 10 read.
            let most = 4 * (21 + 11);
            assert!(comparisons.get() <= most, "{target}: {comparisons:?}");
        }
    }
}
