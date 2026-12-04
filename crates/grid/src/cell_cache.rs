use std::collections::HashMap;
use std::rc::Rc;

use zenkai_types::{CellPos, Range};

use crate::grid::GridCell;
use crate::range_union::RangeUnion;

pub(crate) const KEPT_SLACK_ROWS: u32 = 100;
pub(crate) const KEPT_SLACK_COLS: u16 = 20;

// Cells inside `covered` are replaced by `fresh`, so deleted ones disappear. Cells outside it
// stay while within the slack, so rows scrolled past come back with their last values
// when the workbook is busy; farther ones go, keeping memory near the viewport.
// Only the kept cells are moved or cloned, never the whole old map. Each cell asks two
// indexes built once from `covered`, so the cost does not grow with the number of ranges a
// filtered sheet splits the view into.
pub fn merge(
    old: Rc<HashMap<CellPos, GridCell>>,
    fresh: HashMap<CellPos, GridCell>,
    covered: &[Range],
) -> HashMap<CellPos, GridCell> {
    let inside = RangeUnion::new(covered.to_vec());
    let near = RangeUnion::new(covered.iter().map(with_slack).collect());
    let keep = |pos: &CellPos| !inside.contains(*pos) && near.contains(*pos);
    let mut merged = match Rc::try_unwrap(old) {
        Ok(mut owned) => {
            owned.retain(|pos, _| keep(pos));
            owned
        }
        Err(shared) => shared
            .iter()
            .filter(|(pos, _)| keep(pos))
            .map(|(pos, cell)| (*pos, cell.clone()))
            .collect(),
    };
    merged.extend(fresh);
    merged
}

fn with_slack(range: &Range) -> Range {
    Range::new(
        CellPos::new(
            range.start.row.offset(-i64::from(KEPT_SLACK_ROWS)),
            range.start.col.offset(-i64::from(KEPT_SLACK_COLS)),
        ),
        CellPos::new(
            range.end.row.offset(i64::from(KEPT_SLACK_ROWS)),
            range.end.col.offset(i64::from(KEPT_SLACK_COLS)),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use zenkai_types::{CellStyle, ColIdx, RowIdx, ValueKind};

    fn pos(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn cell(text: &str) -> GridCell {
        GridCell {
            text: text.to_string().into(),
            kind: ValueKind::Text,
            style: CellStyle::default(),
            number_as_text: false,
        }
    }

    fn cache(cells: &[(&str, &str)]) -> HashMap<CellPos, GridCell> {
        cells
            .iter()
            .map(|(at, text)| (pos(at), cell(text)))
            .collect()
    }

    fn covered() -> Vec<Range> {
        vec![Range::parse_a1("A501:C520").unwrap()]
    }

    fn merged(
        known: HashMap<CellPos, GridCell>,
        fresh: HashMap<CellPos, GridCell>,
    ) -> HashMap<CellPos, GridCell> {
        merge(Rc::new(known), fresh, &covered())
    }

    #[test]
    fn known_cells_near_the_new_range_keep_their_values() {
        let result = merged(cache(&[("A450", "old")]), cache(&[("A501", "new")]));
        assert_eq!(result[&pos("A450")].text.as_ref(), "old");
        assert_eq!(result[&pos("A501")].text.as_ref(), "new");
    }

    #[test]
    fn cells_far_from_the_new_range_are_dropped() {
        let result = merged(cache(&[("A1", "far"), ("A600", "near")]), HashMap::new());
        assert!(!result.contains_key(&pos("A1")));
        assert!(result.contains_key(&pos("A600")));
    }

    #[test]
    fn stale_values_inside_the_range_are_replaced_or_removed() {
        let result = merged(
            cache(&[("A501", "stale"), ("B501", "deleted")]),
            cache(&[("A501", "fresh")]),
        );
        assert_eq!(result[&pos("A501")].text.as_ref(), "fresh");
        assert!(!result.contains_key(&pos("B501")));
    }

    #[test]
    fn columns_far_to_the_side_are_dropped() {
        assert!(merged(cache(&[("Z510", "far")]), HashMap::new()).is_empty());
    }

    #[test]
    fn nothing_is_kept_without_a_covered_range() {
        let result = merge(Rc::new(cache(&[("A501", "old")])), HashMap::new(), &[]);
        assert!(result.is_empty());
    }

    #[test]
    fn a_cache_still_shared_with_a_frame_is_left_untouched() {
        let shared = Rc::new(cache(&[("A450", "old"), ("A1", "far")]));
        let result = merge(Rc::clone(&shared), cache(&[("A501", "new")]), &covered());
        assert_eq!(result.len(), 2);
        assert_eq!(shared.len(), 2);
    }

    fn at(row: u32, col: u16) -> CellPos {
        CellPos::new(
            RowIdx::clamped(i64::from(row)),
            ColIdx::clamped(i64::from(col)),
        )
    }

    fn linear_merge(
        old: &HashMap<CellPos, GridCell>,
        fresh: HashMap<CellPos, GridCell>,
        covered: &[Range],
    ) -> HashMap<CellPos, GridCell> {
        let near = |range: &Range, pos: CellPos| {
            pos.row >= range.start.row.offset(-i64::from(KEPT_SLACK_ROWS))
                && pos.row <= range.end.row.offset(i64::from(KEPT_SLACK_ROWS))
                && pos.col >= range.start.col.offset(-i64::from(KEPT_SLACK_COLS))
                && pos.col <= range.end.col.offset(i64::from(KEPT_SLACK_COLS))
        };
        let mut merged: HashMap<CellPos, GridCell> = old
            .iter()
            .filter(|(pos, _)| {
                !covered.iter().any(|range| range.contains(**pos))
                    && covered.iter().any(|range| near(range, **pos))
            })
            .map(|(pos, cell)| (*pos, cell.clone()))
            .collect();
        merged.extend(fresh);
        merged
    }

    // A filtered sheet covers one range per run of shown rows; some are single rows.
    fn covered_ranges() -> impl Strategy<Value = Vec<Range>> {
        proptest::collection::vec(
            (0u32..600, 0u32..30, 0u16..60, 0u16..12).prop_map(|(row, height, col, width)| {
                Range::new(at(row, col), at(row + height, col + width))
            }),
            0..40,
        )
    }

    fn positions() -> impl Strategy<Value = Vec<CellPos>> {
        proptest::collection::vec(
            (0u32..800, 0u16..100).prop_map(|(row, col)| at(row, col)),
            0..300,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

        #[test]
        fn merging_keeps_what_the_scan_of_every_range_kept(
            covered in covered_ranges(),
            known in positions(),
            fresh in positions(),
            shared in any::<bool>(),
        ) {
            let old: HashMap<CellPos, GridCell> =
                known.into_iter().map(|place| (place, cell("old"))).collect();
            let fresh: HashMap<CellPos, GridCell> =
                fresh.into_iter().map(|place| (place, cell("new"))).collect();
            let expected = linear_merge(&old, fresh.clone(), &covered);
            let old = Rc::new(old);
            let _still_shared = shared.then(|| Rc::clone(&old));
            prop_assert_eq!(merge(old, fresh, &covered), expected);
        }
    }
}
