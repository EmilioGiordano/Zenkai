use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx};

use crate::region::{MAX_REGION_CELLS, current_region};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Empty,
    Merged(Range),
    TooLarge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Refused(Refusal),
    // Data touches a multi-cell selection. `expanded` is what Expand the selection would use.
    Adjacent {
        selected: Range,
        expanded: Result<Range, Refusal>,
    },
    Ready(Range),
}

fn union(a: Range, b: Range) -> Range {
    Range::new(
        CellPos::new(a.start.row.min(b.start.row), a.start.col.min(b.start.col)),
        CellPos::new(a.end.row.max(b.end.row), a.end.col.max(b.end.col)),
    )
}

// The up to four strips one cell wide around `range`; the left and right strips leave the
// corners to the top and bottom ones, which reach a column further each way.
fn ring(range: Range) -> Vec<Range> {
    let (top, left) = (
        i64::from(range.start.row.get()),
        i64::from(range.start.col.get()),
    );
    let (bottom, right) = (
        i64::from(range.end.row.get()),
        i64::from(range.end.col.get()),
    );
    let (last_row, last_col) = (i64::from(MAX_ROWS) - 1, i64::from(MAX_COLS) - 1);
    let at = |row: i64, col: i64| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
    let (wide_from, wide_to) = ((left - 1).max(0), (right + 1).min(last_col));
    let mut strips = Vec::with_capacity(4);
    if top > 0 {
        strips.push(Range::new(at(top - 1, wide_from), at(top - 1, wide_to)));
    }
    if bottom < last_row {
        strips.push(Range::new(
            at(bottom + 1, wide_from),
            at(bottom + 1, wide_to),
        ));
    }
    if left > 0 {
        strips.push(Range::new(at(top, left - 1), at(bottom, left - 1)));
    }
    if right < last_col {
        strips.push(Range::new(at(top, right + 1), at(bottom, right + 1)));
    }
    strips
}

// What Remove Duplicates works on. One cell takes its current region; a larger selection is
// clipped to the used range, and data touching it asks first. `filled_within` says whether
// any cell of a range holds something.
pub(crate) fn target(
    selection: Range,
    active: CellPos,
    used_end: CellPos,
    merged: &[Range],
    filled: impl Fn(CellPos) -> bool,
    filled_within: impl Fn(Range) -> bool,
) -> Target {
    let checked = |range: Range, region_cut: bool| -> Result<Range, Refusal> {
        if !filled_within(range) {
            return Err(Refusal::Empty);
        }
        if let Some(first) = merged.iter().find(|merge| merge.intersects(&range)) {
            return Err(Refusal::Merged(*first));
        }
        if region_cut {
            return Err(Refusal::TooLarge);
        }
        Ok(range)
    };
    let region = || {
        let region = current_region(active, &filled);
        (region, region.cell_count() > MAX_REGION_CELLS)
    };
    if selection.start == selection.end {
        let (region, cut) = region();
        return match checked(region, cut) {
            Ok(range) => Target::Ready(range),
            Err(refusal) => Target::Refused(refusal),
        };
    }
    let Some(clipped) = selection.clip_to(used_end) else {
        return Target::Refused(Refusal::Empty);
    };
    let selected = match checked(clipped, false) {
        Ok(range) => range,
        Err(refusal) => return Target::Refused(refusal),
    };
    if !ring(selected).into_iter().any(&filled_within) {
        return Target::Ready(selected);
    }
    let (region, cut) = region();
    Target::Adjacent {
        selected,
        expanded: checked(union(selected, region), cut),
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range};

    use super::{Refusal, Target, ring, target};

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn run(selection: &str, active: &str, used: &str, filled: &[&str], merged: &[&str]) -> Target {
        let filled: Vec<CellPos> = filled.iter().map(|a1| pos(a1)).collect();
        let merged: Vec<Range> = merged.iter().map(|a1| range(a1)).collect();
        target(
            range(selection),
            pos(active),
            pos(used),
            &merged,
            |cell| filled.contains(&cell),
            |within| filled.iter().any(|cell| within.contains(*cell)),
        )
    }

    const BLOCK: [&str; 9] = ["A1", "B1", "C1", "A2", "B2", "C2", "A3", "B3", "C3"];

    #[test]
    fn one_cell_in_a_block_takes_the_whole_block() {
        assert_eq!(
            run("B2", "B2", "C3", &BLOCK, &[]),
            Target::Ready(range("A1:C3"))
        );
    }

    #[test]
    fn one_cell_alone_with_data_is_its_own_target() {
        assert_eq!(
            run("F9", "F9", "F9", &["F9"], &[]),
            Target::Ready(range("F9"))
        );
    }

    #[test]
    fn an_isolated_empty_cell_has_nothing_to_work_on() {
        assert_eq!(
            run("H8", "H8", "C3", &BLOCK, &[]),
            Target::Refused(Refusal::Empty)
        );
    }

    #[test]
    fn an_empty_cell_touching_data_belongs_to_that_block() {
        assert_eq!(
            run("D4", "D4", "C3", &BLOCK, &[]),
            Target::Ready(range("A1:D4"))
        );
    }

    #[test]
    fn a_whole_column_is_clipped_to_the_used_range() {
        let whole = Range::new(pos("B1"), pos("B1048576"));
        let filled = [pos("B1"), pos("B2"), pos("B3")];
        let found = target(
            whole,
            pos("B1"),
            pos("B3"),
            &[],
            |cell| filled.contains(&cell),
            |within| filled.iter().any(|cell| within.contains(*cell)),
        );
        assert_eq!(found, Target::Ready(range("B1:B3")));
    }

    #[test]
    fn select_all_is_the_used_range() {
        let everything = Range::new(pos("A1"), pos("XFD1048576"));
        let filled = ["A1", "B1", "A2", "B2"].map(pos);
        let found = target(
            everything,
            pos("A1"),
            pos("B2"),
            &[],
            |cell| filled.contains(&cell),
            |within| filled.iter().any(|cell| within.contains(*cell)),
        );
        assert_eq!(found, Target::Ready(range("A1:B2")));
    }

    #[test]
    fn a_selection_past_the_used_range_or_with_nothing_in_it_is_empty() {
        let refused = Target::Refused(Refusal::Empty);
        assert_eq!(run("E5:F9", "E5", "C3", &BLOCK, &[]), refused);
        let sparse = ["A1", "H8"];
        assert_eq!(run("C3:E5", "C3", "H8", &sparse, &[]), refused);
    }

    #[test]
    fn data_touching_a_selection_asks_what_to_do_and_names_the_expansion() {
        let filled = ["A1", "B1", "C1", "A2", "B2", "C2", "E1", "E2"];
        assert_eq!(
            run("B1:C2", "B1", "E2", &filled, &[]),
            Target::Adjacent {
                selected: range("B1:C2"),
                expanded: Ok(range("A1:C2")),
            }
        );
    }

    #[test]
    fn a_diagonal_neighbour_alone_counts_as_touching() {
        let filled = ["B2", "C2", "B3", "C3", "D4"];
        assert!(matches!(
            run("B2:C3", "B2", "D4", &filled, &[]),
            Target::Adjacent { .. }
        ));
    }

    #[test]
    fn data_two_cells_away_does_not_touch() {
        let filled = ["B2", "C2", "B3", "C3", "E2"];
        assert_eq!(
            run("B2:C3", "B2", "E2", &filled, &[]),
            Target::Ready(range("B2:C3"))
        );
    }

    #[test]
    fn a_selection_on_the_sheet_edge_has_a_ring_only_where_the_sheet_goes_on() {
        assert_eq!(ring(range("A1:B2")), [range("A3:C3"), range("C1:C2")]);
        assert_eq!(ring(range("B2:C3")).len(), 4);
    }

    #[test]
    fn a_merged_range_in_the_target_names_the_first_one() {
        let merges = ["E5:F6", "B2:B3", "A3:A4"];
        assert_eq!(
            run("B2", "B2", "C3", &BLOCK, &merges),
            Target::Refused(Refusal::Merged(range("B2:B3")))
        );
        assert_eq!(
            run("A1:C3", "A1", "C3", &BLOCK, &["C3:D4"]),
            Target::Refused(Refusal::Merged(range("C3:D4")))
        );
    }

    #[test]
    fn a_merged_range_outside_the_target_does_not_matter() {
        assert_eq!(
            run("B2", "B2", "C3", &BLOCK, &["E5:F6"]),
            Target::Ready(range("A1:C3"))
        );
    }

    #[test]
    fn a_region_that_reaches_the_search_cap_is_too_large() {
        let found = target(range("A1"), pos("A1"), pos("A1"), &[], |_| true, |_| true);
        assert_eq!(found, Target::Refused(Refusal::TooLarge));
    }

    #[test]
    fn the_expansion_is_checked_for_merged_and_too_large_but_not_for_touching_again() {
        let filled = ["A1", "B1", "A2", "B2", "C1", "D1"];
        assert_eq!(
            run("A1:B2", "A1", "D2", &filled, &["C1:D2"]),
            Target::Adjacent {
                selected: range("A1:B2"),
                expanded: Err(Refusal::Merged(range("C1:D2"))),
            }
        );
        let found = target(
            range("A1:B2"),
            pos("A1"),
            pos("B3"),
            &[],
            |_| true,
            |_| true,
        );
        assert_eq!(
            found,
            Target::Adjacent {
                selected: range("A1:B2"),
                expanded: Err(Refusal::TooLarge),
            }
        );
    }
}
