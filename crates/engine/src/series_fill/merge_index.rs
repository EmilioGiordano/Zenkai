use zenkai_types::{Range, RowIdx};

struct Entry {
    merge: Range,
    order: usize,
}

// Merges sorted by first row, with the last row any merge of a subtree reaches stored at the
// subtree's middle entry, so a run only visits the merges near its rows.
pub(super) struct MergeIndex {
    entries: Vec<Entry>,
    reach: Vec<RowIdx>,
}

impl MergeIndex {
    pub(super) fn new(merges: Vec<Range>) -> MergeIndex {
        let mut entries: Vec<Entry> = merges
            .into_iter()
            .enumerate()
            .map(|(order, merge)| Entry { merge, order })
            .collect();
        entries.sort_by_key(|entry| entry.merge.start.row);
        let mut reach: Vec<RowIdx> = entries.iter().map(|entry| entry.merge.end.row).collect();
        if !entries.is_empty() {
            reach_of(&entries, &mut reach, 0, entries.len());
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
        if self.reach[middle] < run.start.row {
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

fn reach_of(entries: &[Entry], reach: &mut [RowIdx], from: usize, to: usize) -> RowIdx {
    let middle = from + (to - from) / 2;
    let mut top = entries[middle].merge.end.row;
    if from < middle {
        top = top.max(reach_of(entries, reach, from, middle));
    }
    if middle + 1 < to {
        top = top.max(reach_of(entries, reach, middle + 1, to));
    }
    reach[middle] = top;
    top
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use zenkai_types::{CellPos, ColIdx};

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
}
