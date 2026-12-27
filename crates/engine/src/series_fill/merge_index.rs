use zenkai_types::{ColIdx, Range, RowIdx};

struct Entry {
    merge: Range,
    order: usize,
}

// What the merges of a subtree reach between them.
#[derive(Clone, Copy)]
struct Reach {
    last_row: RowIdx,
    first_col: ColIdx,
    last_col: ColIdx,
}

impl Reach {
    fn of(merge: &Range) -> Reach {
        Reach {
            last_row: merge.end.row,
            first_col: merge.start.col,
            last_col: merge.end.col,
        }
    }

    fn with(self, other: Reach) -> Reach {
        Reach {
            last_row: self.last_row.max(other.last_row),
            first_col: self.first_col.min(other.first_col),
            last_col: self.last_col.max(other.last_col),
        }
    }

    fn misses(&self, run: &Range) -> bool {
        self.last_row < run.start.row
            || self.last_col < run.start.col
            || self.first_col > run.end.col
    }
}

// Merges sorted by first row and column, with the reach of a subtree stored at its middle entry,
// so a run only visits the merges near its rows and columns.
pub(super) struct MergeIndex {
    entries: Vec<Entry>,
    reach: Vec<Reach>,
}

impl MergeIndex {
    pub(super) fn new(merges: Vec<Range>) -> MergeIndex {
        let mut entries: Vec<Entry> = merges
            .into_iter()
            .enumerate()
            .map(|(order, merge)| Entry { merge, order })
            .collect();
        entries.sort_by_key(|entry| (entry.merge.start.row, entry.merge.start.col));
        let mut reach: Vec<Reach> = entries
            .iter()
            .map(|entry| Reach::of(&entry.merge))
            .collect();
        if !entries.is_empty() {
            reach_of(&mut reach, 0, entries.len());
        }
        MergeIndex { entries, reach }
    }

    // The first merge in the order the sheet lists them, as a scan of all of them finds.
    pub(super) fn first_intersecting(&self, run: Range) -> Option<Range> {
        let mut best = None;
        self.search(0, self.entries.len(), run, &mut best);
        best.map(|entry: &Entry| entry.merge)
    }

    fn search<'a>(&'a self, from: usize, to: usize, run: Range, best: &mut Option<&'a Entry>) {
        if from >= to {
            return;
        }
        let middle = from + (to - from) / 2;
        if self.reach[middle].misses(&run) {
            return;
        }
        self.search(from, middle, run, best);
        let entry = &self.entries[middle];
        if entry.merge.start.row > run.end.row {
            return;
        }
        if entry.merge.intersects(&run) && best.is_none_or(|found| entry.order < found.order) {
            *best = Some(entry);
        }
        self.search(middle + 1, to, run, best);
    }
}

fn reach_of(reach: &mut [Reach], from: usize, to: usize) -> Reach {
    let middle = from + (to - from) / 2;
    let mut all = reach[middle];
    if from < middle {
        all = all.with(reach_of(reach, from, middle));
    }
    if middle + 1 < to {
        all = all.with(reach_of(reach, middle + 1, to));
    }
    reach[middle] = all;
    all
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use proptest::prelude::*;
    use zenkai_types::{CellPos, MAX_COLS, MAX_ROWS};

    use super::*;

    fn range(top: u32, left: u16, bottom: u32, right: u16) -> Range {
        Range::new(
            CellPos::new(
                RowIdx::clamped(i64::from(top)),
                ColIdx::clamped(i64::from(left)),
            ),
            CellPos::new(
                RowIdx::clamped(i64::from(bottom)),
                ColIdx::clamped(i64::from(right)),
            ),
        )
    }

    fn any_range() -> impl Strategy<Value = Range> {
        (1..60u32, 1..8u16, 0..20u32, 0..4u16)
            .prop_map(|(top, left, tall, wide)| range(top, left, top + tall, left + wide))
    }

    proptest! {
        // Overlapping merges are allowed: a hostile file can list them.
        #[test]
        fn finds_what_a_scan_of_every_merge_finds(
            merges in proptest::collection::vec(any_range(), 0..40),
            runs in proptest::collection::vec(any_range(), 1..40),
        ) {
            let index = MergeIndex::new(merges.clone());
            for run in runs {
                let scanned = merges.iter().find(|merge| merge.intersects(&run)).copied();
                prop_assert_eq!(index.first_intersecting(run), scanned);
            }
        }
    }

    #[test]
    fn merges_beside_the_run_are_not_visited_one_by_one() {
        let filled = MAX_COLS / 2;
        let merges = (0..MAX_COLS)
            .filter(|col| *col != filled)
            .map(|col| range(0, col, MAX_ROWS - 1, col))
            .collect();
        let started = Instant::now();
        let index = MergeIndex::new(merges);
        for row in 0..200_000 {
            let run = range(row, filled, row, filled);
            assert_eq!(index.first_intersecting(run), None);
        }
        // One by one they are three thousand million.
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
