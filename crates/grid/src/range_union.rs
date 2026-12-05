use zenkai_types::{CellPos, Range};

// Membership of a position in the union of many ranges, in two binary searches however many
// ranges there are. The rows are cut into bands where the set of ranges does not change, and
// each band keeps its columns as sorted runs that do not touch.
pub(crate) struct RangeUnion {
    bands: Vec<Band>,
}

struct Band {
    first_row: u32,
    cols: Vec<(u16, u16)>,
}

struct Active {
    last_row: u32,
    first_col: u16,
    last_col: u16,
}

impl RangeUnion {
    pub(crate) fn new(mut ranges: Vec<Range>) -> RangeUnion {
        ranges.sort_unstable_by_key(|range| range.start.row);
        let mut edges: Vec<u32> = ranges
            .iter()
            .flat_map(|range| [range.start.row.get(), range.end.row.get() + 1])
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let mut bands: Vec<Band> = Vec::with_capacity(edges.len());
        let mut active: Vec<Active> = Vec::new();
        let mut next = 0;
        for first_row in edges {
            while let Some(range) = ranges
                .get(next)
                .filter(|range| range.start.row.get() <= first_row)
            {
                active.push(Active {
                    last_row: range.end.row.get(),
                    first_col: range.start.col.get(),
                    last_col: range.end.col.get(),
                });
                next += 1;
            }
            active.retain(|range| range.last_row >= first_row);
            let cols = column_runs(&active);
            if bands.last().is_none_or(|band| band.cols != cols) {
                bands.push(Band { first_row, cols });
            }
        }
        RangeUnion { bands }
    }

    pub(crate) fn contains(&self, pos: CellPos) -> bool {
        let row = pos.row.get();
        let reached = self.bands.partition_point(|band| band.first_row <= row);
        let Some(band) = self.bands[..reached].last() else {
            return false;
        };
        let col = pos.col.get();
        let reached = band.cols.partition_point(|(first, _)| *first <= col);
        band.cols[..reached]
            .last()
            .is_some_and(|(_, last)| *last >= col)
    }
}

fn column_runs(active: &[Active]) -> Vec<(u16, u16)> {
    let mut cols: Vec<(u16, u16)> = active
        .iter()
        .map(|range| (range.first_col, range.last_col))
        .collect();
    cols.sort_unstable();
    let mut runs: Vec<(u16, u16)> = Vec::with_capacity(cols.len());
    for (first, last) in cols {
        match runs.last_mut() {
            Some((_, end)) if first <= *end + 1 => *end = (*end).max(last),
            _ => runs.push((first, last)),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use zenkai_types::{ColIdx, RowIdx};

    fn at(row: u32, col: u16) -> CellPos {
        CellPos::new(
            RowIdx::clamped(i64::from(row)),
            ColIdx::clamped(i64::from(col)),
        )
    }

    fn range(rows: (u32, u32), cols: (u16, u16)) -> Range {
        Range::new(at(rows.0, cols.0), at(rows.1, cols.1))
    }

    #[test]
    fn nothing_is_inside_an_empty_union() {
        assert!(!RangeUnion::new(Vec::new()).contains(at(0, 0)));
    }

    #[test]
    fn the_edges_of_a_range_are_inside_and_the_next_line_is_not() {
        let union = RangeUnion::new(vec![range((10, 12), (2, 4))]);
        assert!(union.contains(at(10, 2)) && union.contains(at(12, 4)));
        assert!(!union.contains(at(9, 2)) && !union.contains(at(13, 4)));
        assert!(!union.contains(at(11, 1)) && !union.contains(at(11, 5)));
    }

    #[test]
    fn ranges_that_touch_or_overlap_form_one_run() {
        let union = RangeUnion::new(vec![
            range((0, 5), (0, 3)),
            range((3, 8), (4, 6)),
            range((20, 20), (9, 9)),
        ]);
        assert!(union.contains(at(4, 3)) && union.contains(at(4, 4)));
        assert!(union.contains(at(8, 6)) && !union.contains(at(9, 6)));
        assert!(union.contains(at(20, 9)) && !union.contains(at(20, 8)));
    }

    fn ranges() -> impl Strategy<Value = Vec<Range>> {
        proptest::collection::vec(
            (0u32..300, 0u32..40, 0u16..40, 0u16..8).prop_map(|(row, height, col, width)| {
                range((row, row + height), (col, col + width))
            }),
            0..30,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

        #[test]
        fn membership_matches_asking_every_range(
            ranges in ranges(),
            probes in proptest::collection::vec((0u32..360, 0u16..52), 0..120),
        ) {
            let union = RangeUnion::new(ranges.clone());
            for (row, col) in probes {
                let pos = at(row, col);
                prop_assert_eq!(
                    union.contains(pos),
                    ranges.iter().any(|range| range.contains(pos)),
                );
            }
        }
    }
}
