use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::mem::size_of;

use crate::cf_parts::{Parts, FORMAT_PARTS};
#[cfg(test)]
use crate::cf_results::allocated_cells_bytes;
use crate::cf_results::{cells_bytes, give_places_back, growth_with, list_bytes, list_places};
use crate::cf_runs::{bounding_box, inside, Rect};

// Splitting fewer areas than this saves no check worth the box it needs.
const LEAF_AREAS: usize = 8;

/// Which rules of a sheet give something to a cell, by the position of the rule in the
/// priority order, so that reading a cell does not look at the rules that do not reach it.
#[derive(Default)]
pub(crate) struct CfIndex {
    // The rules holding a result of their own for the cell, the one that wins first, which is the
    // order they are evaluated in. Never empty.
    cells: HashMap<(i32, i32), Vec<u32>>,
    // What the lists take.
    listed: usize,
    blanks: AreaTree,
}

fn runs_bytes(runs: &[u32]) -> usize {
    list_bytes::<u32>(list_places(runs.len()))
}

impl CfIndex {
    pub(crate) fn add(&mut self, cell: (i32, i32), run: u32) {
        let runs = self.cells.entry(cell).or_default();
        if let Err(at) = place_of(runs, run) {
            self.listed -= runs_bytes(runs);
            runs.insert(at, run);
            self.listed += runs_bytes(runs);
        }
    }

    pub(crate) fn remove(&mut self, cell: (i32, i32), run: u32) {
        let Entry::Occupied(mut entry) = self.cells.entry(cell) else {
            return;
        };
        let runs = entry.get_mut();
        if let Ok(at) = place_of(runs, run) {
            self.listed -= runs_bytes(runs);
            runs.remove(at);
            self.listed += runs_bytes(runs);
            if runs.capacity() > 2 * list_places(runs.len()) {
                runs.shrink_to(list_places(runs.len()));
            }
        }
        if runs.is_empty() {
            entry.remove();
        }
    }

    pub(crate) fn give_places_back(&mut self) {
        give_places_back(&mut self.cells);
    }

    pub(crate) fn growth_with(&self, cell: (i32, i32)) -> usize {
        growth_with(&self.cells, cell)
    }

    /// What the cells take, once for all the rules with a result for them. What the areas do is
    /// `AREA_BYTES` for each.
    pub(crate) fn bytes(&self) -> usize {
        cells_bytes(&self.cells) + self.listed
    }

    #[cfg(test)]
    pub(crate) fn allocated_bytes(&self) -> usize {
        let lists = self
            .cells
            .values()
            .map(|runs| list_bytes::<u32>(runs.capacity()));
        allocated_cells_bytes(&self.cells) + lists.sum::<usize>()
    }

    // `areas` are the ones of the rules that format blanks, each with its rule, and `parts` what
    // each rule of the sheet changes in a blank.
    pub(crate) fn set_blank_areas(&mut self, areas: Vec<(Rect, u32)>, parts: Vec<Parts>) {
        self.blanks = AreaTree::new(areas, parts);
    }

    // The rules to read for a cell, the one that wins first: the ones with a result for it and,
    // when it is blank, the last one to change each part among those that format the blanks of an
    // area holding it. How a cell looks does not depend on the others.
    pub(crate) fn runs_at(&self, row: i32, column: i32, blank: bool) -> Cow<'_, [u32]> {
        let own = self
            .cells
            .get(&(row, column))
            .map_or(&[][..], Vec::as_slice);
        if !blank {
            return Cow::Borrowed(own);
        }
        let mut runs = own.to_vec();
        runs.extend(self.blanks.last_at((row, column)));
        runs.sort_unstable_by_key(|run| Reverse(*run));
        runs.dedup();
        Cow::Owned(runs)
    }
}

fn place_of(runs: &[u32], run: u32) -> Result<usize, usize> {
    runs.binary_search_by(|held| run.cmp(held))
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

/// What an area takes in the tree at most, in lists that may have as much room again as they use.
/// Only a node of more than `LEAF_AREAS` has halves, so there are at most half as many boxes as
/// areas, and a quarter as many nodes with halves.
pub(crate) const AREA_BYTES: usize =
    2 * size_of::<(Rect, u32)>() + size_of::<Rect>() + size_of::<Lasts>() / 2;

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
            self.find(&self.areas, 1, cell, &mut found);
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

    // The last rule below a node with halves to change a part that `found` has from an earlier
    // one, or 0 when nothing there is later.
    fn later_than(&self, found: &Lasts, node: usize) -> u32 {
        let lasts = self.lasts.get(node).into_iter().flatten().zip(found);
        let later = lasts.filter(|(last, found)| last > found);
        later.map(|(last, _)| *last).max().unwrap_or(0)
    }

    // Looks below a node that holds the cell, starting with the half that has the later rule:
    // most of the others are then skipped. One walk finds every part, so it never looks at more
    // than listing all the rules there does.
    fn find(&self, areas: &[(Rect, u32)], node: usize, cell: (i32, i32), found: &mut Lasts) {
        if areas.len() <= LEAF_AREAS {
            self.look_at(areas, cell, found);
            return;
        }
        let (first, second) = areas.split_at(areas.len() / 2);
        let mut halves = [(first, 2 * node), (second, 2 * node + 1)];
        if self.later_than(found, 2 * node + 1) > self.later_than(found, 2 * node) {
            halves.reverse();
        }
        for (areas, node) in halves {
            let may_change = areas.len() <= LEAF_AREAS || self.later_than(found, node) != 0;
            if may_change && self.holds(node, cell) {
                self.find(areas, node, cell, found);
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

#[cfg(test)]
mod tests {
    use super::{checks, inside, note_last, AreaTree, Lasts, Parts, Rect, LEAF_AREAS};
    use crate::cf_parts::FORMAT_PARTS;

    const CELL: (i32, i32) = (30, 13);

    // The boxes and areas to look at to list every rule that holds the cell.
    fn checks_to_list(tree: &AreaTree, areas: &[(Rect, u32)], node: usize) -> usize {
        if !inside(tree.boxes[node], CELL.0, CELL.1) {
            return 1;
        }
        if areas.len() <= LEAF_AREAS {
            return 1 + areas.len();
        }
        let (first, second) = areas.split_at(areas.len() / 2);
        1 + checks_to_list(tree, first, 2 * node) + checks_to_list(tree, second, 2 * node + 1)
    }

    fn assert_finds_the_last(areas: Vec<(Rect, u32)>, parts: Vec<Parts>, what: &str) {
        let mut expected = Lasts::default();
        for &(area, run) in &areas {
            if inside(area, CELL.0, CELL.1) {
                note_last(&mut expected, run, &parts);
            }
        }
        let tree = AreaTree::new(areas, parts);
        checks::take();
        let found: Vec<u32> = tree.last_at(CELL).collect();
        let checked = checks::take();
        let expected: Vec<u32> = expected.iter().filter_map(|l| l.checked_sub(1)).collect();
        assert_eq!(found, expected, "{what}");
        let listing = checks_to_list(&tree, &tree.areas, 1);
        assert!(checked <= listing, "{checked} of {listing} checks, {what}");
    }

    #[test]
    fn a_cell_between_the_areas_takes_no_more_than_listing_its_rules() {
        // Above, below and at both sides of the cell, so that boxes hold it and no area does.
        let around = |at: i32| {
            let far = at / 4 % 40;
            match at % 4 {
                0 => (1, 1, 31 + far, 12),
                1 => (1, 14, 31 + far, 26),
                2 => (1, 1 + far % 13, 29, 26),
                _ => (31, 1 + far % 13, 60, 26),
            }
        };
        let holding = |at: i32| (1 + at % 7, 1 + at % 5, 30 + at % 11, 13 + at % 3);
        for held in [0, 1, 100] {
            for together in [true, false] {
                let areas = (0..4000_i32).zip(0u32..).map(|(at, run)| {
                    let area = if at < held { holding(at) } else { around(at) };
                    (area, run)
                });
                let parts = (0..4000).map(|run| match together {
                    true => 1 << (run * FORMAT_PARTS / 4000),
                    false => 1 << (run % FORMAT_PARTS),
                });
                let what = format!("{held} areas with the cell, together {together}");
                assert_finds_the_last(areas.collect(), parts.collect(), &what);
            }
        }
    }
}
