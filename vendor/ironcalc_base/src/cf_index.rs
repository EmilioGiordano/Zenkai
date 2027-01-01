use std::collections::hash_map::Entry;
use std::collections::HashMap;

use crate::cf_parts::{Parts, FORMAT_PARTS};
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

    // `areas` are the ones of the rules that format blanks, each with its rule, and `parts` what
    // each rule of the sheet changes in a blank.
    pub(crate) fn set_blank_areas(&mut self, areas: Vec<(Rect, u32)>, parts: Vec<Parts>) {
        self.blanks = AreaTree::new(areas, parts);
    }

    // The rules to read for a cell, in priority order: the ones with a result for it and, when it
    // is blank, the last one to change each part among those that format the blanks of an area
    // holding it. How a cell looks does not depend on the others.
    pub(crate) fn runs_at(&self, row: i32, column: i32, blank: bool) -> Vec<u32> {
        let mut runs = self.cells.get(&(row, column)).cloned().unwrap_or_default();
        if blank {
            runs.extend(self.blanks.last_at((row, column)));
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
    // Of each node with halves. At most one for every four areas, as `LEAF_AREAS` are not split.
    lasts: Vec<Lasts>,
    // What each rule changes in a blank.
    parts: Vec<Parts>,
}

// The last rule to change each part among some areas, as one past its position; 0 when none does.
type Lasts = [u32; FORMAT_PARTS];

impl AreaTree {
    fn new(mut areas: Vec<(Rect, u32)>, parts: Vec<Parts>) -> AreaTree {
        let mut boxes = Vec::new();
        split(&mut areas, 1, 0, &mut boxes);
        let mut lasts = Vec::new();
        note_lasts(&areas, &parts, 1, &mut lasts);
        AreaTree {
            areas,
            boxes,
            lasts,
            parts,
        }
    }

    fn holds(&self, node: usize, (row, column): (i32, i32)) -> bool {
        #[cfg(test)]
        checks::count(1);
        self.boxes
            .get(node)
            .is_some_and(|&around| inside(around, row, column))
    }

    // The last rule to change each part at a cell, some more than once.
    fn last_at(&self, cell: (i32, i32)) -> impl Iterator<Item = u32> {
        let mut found = Lasts::default();
        if self.holds(1, cell) {
            if self.lasts.is_empty() {
                self.look_at(&self.areas, cell, &mut found);
            } else {
                for part in 0..FORMAT_PARTS {
                    self.find(&self.areas, 1, cell, part, &mut found);
                }
            }
        }
        found.into_iter().filter_map(|last| last.checked_sub(1))
    }

    fn look_at(&self, areas: &[(Rect, u32)], (row, column): (i32, i32), found: &mut Lasts) {
        #[cfg(test)]
        checks::count(areas.len());
        for &(area, run) in areas {
            if inside(area, row, column) {
                note_last(found, run, &self.parts);
            }
        }
    }

    // Looks for the last rule to change `part` below a node that holds the cell, starting with
    // the half that has the later one: most of the others are then skipped.
    fn find(
        &self,
        areas: &[(Rect, u32)],
        node: usize,
        cell: (i32, i32),
        part: usize,
        found: &mut Lasts,
    ) {
        if areas.len() <= LEAF_AREAS {
            self.look_at(areas, cell, found);
            return;
        }
        let last = |node: usize| self.lasts.get(node).map_or(0, |lasts| lasts[part]);
        if last(node) <= found[part] {
            return;
        }
        let (first, second) = areas.split_at(areas.len() / 2);
        let mut halves = [(first, 2 * node), (second, 2 * node + 1)];
        if last(2 * node + 1) > last(2 * node) {
            halves.reverse();
        }
        for (areas, node) in halves {
            if self.holds(node, cell) {
                self.find(areas, node, cell, part, found);
            }
        }
    }
}

fn note_last(lasts: &mut Lasts, run: u32, parts: &[Parts]) {
    let parts = parts.get(run as usize).copied().unwrap_or_default();
    for (part, last) in lasts.iter_mut().enumerate() {
        if parts & (1 << part) != 0 {
            *last = (*last).max(run + 1);
        }
    }
}

// Notes in `lasts` the nodes with halves below `node`, which has the areas `areas`.
fn note_lasts(
    areas: &[(Rect, u32)],
    parts: &[Parts],
    node: usize,
    lasts: &mut Vec<Lasts>,
) -> Lasts {
    let mut own = Lasts::default();
    if areas.len() <= LEAF_AREAS {
        for &(_, run) in areas {
            note_last(&mut own, run, parts);
        }
        return own;
    }
    let (first, second) = areas.split_at(areas.len() / 2);
    let first = note_lasts(first, parts, 2 * node, lasts);
    let second = note_lasts(second, parts, 2 * node + 1, lasts);
    for (last, halves) in own.iter_mut().zip(first.into_iter().zip(second)) {
        *last = halves.0.max(halves.1);
    }
    if lasts.len() <= node {
        lasts.resize(node + 1, Lasts::default());
    }
    lasts[node] = own;
    own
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
    // By the others after it, so that equal areas end up together: a box around them alone holds
    // no cell that they do not.
    areas.select_nth_unstable_by_key(middle, |(area, _)| {
        [0, 1, 2, 3].map(|next| coordinate(*area, (axis + next) % 4))
    });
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
