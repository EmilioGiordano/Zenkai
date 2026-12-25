use std::collections::hash_map::Entry;
use std::collections::HashMap;

use crate::cf_runs::{bounding_box, inside, Rect};

// Splitting fewer areas than this saves no check worth the box it needs.
const LEAF_AREAS: usize = 8;

/// Which rules of a sheet give something to a cell, by the position of the rule in the
/// priority order, so that reading a cell does not look at the rules that do not reach it.
#[derive(Default)]
pub(crate) struct CfIndex {
    // The rules holding a result of their own for the cell, in priority order. Never empty.
    cells: HashMap<(i32, i32), Vec<u32>>,
    blanks: AreaTree,
}

impl CfIndex {
    pub(crate) fn add(&mut self, cell: (i32, i32), run: u32) {
        let runs = self.cells.entry(cell).or_default();
        if let Err(at) = runs.binary_search(&run) {
            runs.insert(at, run);
        }
    }

    pub(crate) fn remove(&mut self, cell: (i32, i32), run: u32) {
        let Entry::Occupied(mut entry) = self.cells.entry(cell) else {
            return;
        };
        let runs = entry.get_mut();
        if let Ok(at) = runs.binary_search(&run) {
            runs.remove(at);
        }
        if runs.is_empty() {
            entry.remove();
        }
    }

    // `areas` are the ones of the rules that format blanks, each with its rule.
    pub(crate) fn set_blank_areas(&mut self, areas: Vec<(Rect, u32)>) {
        self.blanks = AreaTree::new(areas);
    }

    // The rules to read for a cell, in priority order: the ones with a result for it and,
    // when it is blank, the ones that format the blanks of an area holding it.
    pub(crate) fn runs_at(&self, row: i32, column: i32, blank: bool) -> Vec<u32> {
        let mut runs = self.cells.get(&(row, column)).cloned().unwrap_or_default();
        if blank {
            self.blanks
                .collect(&self.blanks.areas, 1, (row, column), &mut runs);
            runs.sort_unstable();
            runs.dedup();
        }
        runs
    }
}

// The areas split in two halves again and again, each time by one of their four coordinates,
// with the box around every part: a part whose box misses the cell is skipped whole. The box
// of node `n` is at `boxes[n]` and its halves are the nodes `2n` and `2n + 1`.
#[derive(Default)]
struct AreaTree {
    areas: Vec<(Rect, u32)>,
    boxes: Vec<Rect>,
}

impl AreaTree {
    fn new(mut areas: Vec<(Rect, u32)>) -> AreaTree {
        let mut boxes = Vec::new();
        split(&mut areas, 1, 0, &mut boxes);
        AreaTree { areas, boxes }
    }

    fn collect(
        &self,
        areas: &[(Rect, u32)],
        node: usize,
        (row, column): (i32, i32),
        runs: &mut Vec<u32>,
    ) {
        #[cfg(test)]
        checks::count(1);
        if !self
            .boxes
            .get(node)
            .is_some_and(|&around| inside(around, row, column))
        {
            return;
        }
        if areas.len() <= LEAF_AREAS {
            #[cfg(test)]
            checks::count(areas.len());
            runs.extend(
                areas
                    .iter()
                    .filter(|(area, _)| inside(*area, row, column))
                    .map(|(_, run)| *run),
            );
            return;
        }
        let (first, second) = areas.split_at(areas.len() / 2);
        self.collect(first, 2 * node, (row, column), runs);
        self.collect(second, 2 * node + 1, (row, column), runs);
    }
}

fn coordinate((row1, column1, row2, column2): Rect, axis: usize) -> i32 {
    [row1, column1, row2, column2][axis]
}

fn split(areas: &mut [(Rect, u32)], node: usize, axis: usize, boxes: &mut Vec<Rect>) {
    let Some(around) = bounding_box(areas.iter().map(|(area, _)| *area)) else {
        return;
    };
    if boxes.len() <= node {
        boxes.resize(node + 1, around);
    }
    boxes[node] = around;
    if areas.len() <= LEAF_AREAS {
        return;
    }
    // A coordinate all the areas share tells nothing apart.
    let first_area = areas[0].0;
    let axis = (axis..axis + 4)
        .map(|axis| axis % 4)
        .find(|&axis| {
            areas
                .iter()
                .any(|(area, _)| coordinate(*area, axis) != coordinate(first_area, axis))
        })
        .unwrap_or(axis);
    let middle = areas.len() / 2;
    areas.select_nth_unstable_by_key(middle, |(area, _)| coordinate(*area, axis));
    let (first, second) = areas.split_at_mut(middle);
    split(first, 2 * node, (axis + 1) % 4, boxes);
    split(second, 2 * node + 1, (axis + 1) % 4, boxes);
}

// How many boxes, areas and rules the lookups of this thread have looked at.
// Finding the readers of changed cells counts each it lists too.
#[cfg(test)]
pub(crate) mod checks {
    use std::cell::Cell;

    thread_local! {
        static CHECKS: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn count(checks: usize) {
        CHECKS.with(|total| total.set(total.get() + checks));
    }

    pub(crate) fn take() -> usize {
        CHECKS.with(|total| total.replace(0))
    }
}
