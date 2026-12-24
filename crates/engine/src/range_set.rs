#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use zenkai_types::{CellPos, ColIdx, LineAxis, LineChange, LineOp, Range, RowIdx};

use crate::kept_beside::Weight;

// Splitting ranges that overlap takes steps too: past this many per range kept, the rest is
// left out, so a file of overlapping ranges cannot make an open slow.
const STEPS_PER_RANGE: usize = 4;

// Sorted by top-left cell, rows first. The middle of a slice of `hulls` is the hull of that
// slice of `ranges`, halves nesting alike, so a lookup skips every half it cannot meet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RangeSet {
    ranges: Vec<Range>,
    hulls: Vec<Range>,
}

impl RangeSet {
    pub(crate) fn weigh(&self, weight: &mut Weight) {
        weight.list(&self.ranges);
        weight.list(&self.hulls);
    }

    pub fn of(ranges: impl IntoIterator<Item = Range>) -> RangeSet {
        RangeSet::indexed(merged(ranges.into_iter().collect()))
    }

    fn indexed(ranges: Vec<Range>) -> RangeSet {
        let mut hulls = ranges.clone();
        fill_hulls(&ranges, &mut hulls);
        RangeSet { ranges, hulls }
    }

    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = Range> + '_ {
        self.ranges.iter().copied()
    }

    pub fn hull(&self) -> Option<Range> {
        self.hulls.get(self.hulls.len() / 2).copied()
    }

    pub fn contains(&self, pos: CellPos) -> bool {
        self.meets(Range::single(pos))
    }

    fn meets(&self, area: Range) -> bool {
        meets(&self.ranges, &self.hulls, area)
    }

    pub fn joined(&self, other: &RangeSet) -> RangeSet {
        if other.is_empty() {
            return self.clone();
        }
        RangeSet::of(self.iter().chain(other.iter()))
    }

    // At most `most` ranges that do not overlap, and what does not fit in them. A set whose
    // ranges overlap would be split by every cut once per range over it.
    pub fn disjoint(
        ranges: impl IntoIterator<Item = Range>,
        most: usize,
    ) -> (RangeSet, Vec<Range>) {
        let mut open: BTreeSet<(u32, u16, u32, u16)> = merged(ranges.into_iter().collect())
            .into_iter()
            .map(|range| {
                let (start, end) = (range.start, range.end);
                (
                    start.row.get(),
                    start.col.get(),
                    end.row.get(),
                    end.col.get(),
                )
            })
            .collect();
        // The last column and row of each kept range still open, by its first column.
        let mut above = BTreeMap::new();
        let mut kept = Vec::new();
        for _ in 0..most.saturating_mul(STEPS_PER_RANGE) {
            if kept.len() == most {
                break;
            }
            let Some((r1, c1, r2, c2)) = open.pop_first() else {
                break;
            };
            let Some((first, last, bottom)) = last_above(&mut above, r1, c1, c2) else {
                above.insert(c1, (c2, r2));
                kept.extend(rect(r1, c1, r2, c2));
                continue;
            };
            if c1 < first {
                open.insert((r1, c1, r2, first - 1));
            }
            if last < c2 {
                open.insert((r1, last + 1, r2, c2));
            }
            if bottom < r2 {
                open.insert((bottom + 1, c1.max(first), r2, c2.min(last)));
            }
        }
        let rest = open
            .into_iter()
            .filter_map(|(r1, c1, r2, c2)| rect(r1, c1, r2, c2))
            .collect();
        (RangeSet::of(kept), rest)
    }

    pub fn shifted(&self, op: LineOp) -> RangeSet {
        RangeSet::of(self.iter().filter_map(|range| {
            // Excel moves nothing of a whole column or row whose own lines come and go.
            if spans_axis(range, op.axis) {
                Some(range)
            } else {
                shifted(range, op)
            }
        }))
    }

    // Moves the ranges and applies `left`, what the opposite move left here. Returns what the
    // opposite of this one needs to give back exactly the cells held now.
    pub fn move_lines(&mut self, op: LineOp, left: &MoveLeft) -> MoveLeft {
        let mut moved = self.shifted(op);
        moved.take(&left.extra);
        let moved = moved.joined(&left.missing);
        let back = moved.shifted(reversed(op));
        let mut extra = back.clone();
        extra.take(self);
        let mut missing = std::mem::replace(self, moved);
        missing.take(&back);
        MoveLeft { missing, extra }
    }

    // Removes the cells of `cuts` and returns those that were held.
    pub fn take(&mut self, cuts: &RangeSet) -> RangeSet {
        if !cuts.iter().any(|cut| self.meets(cut)) {
            return RangeSet::default();
        }
        let mut kept = Vec::new();
        let mut taken = Vec::new();
        for area in &self.ranges {
            let mut hits = Vec::new();
            collect_meeting(&cuts.ranges, &cuts.hulls, *area, &mut hits);
            taken.extend(hits.iter().filter_map(|hit| area.intersection(hit)));
            subtract_sorted(*area, &hits, &mut kept);
        }
        *self = RangeSet::of(kept);
        RangeSet::of(taken)
    }
}

// The cells moving the lines back does not bring, and those it brings that were not held:
// a delete joins the ranges it leaves touching.
#[derive(Clone, Debug, Default)]
pub struct MoveLeft {
    missing: RangeSet,
    extra: RangeSet,
}

impl MoveLeft {
    pub(crate) fn weigh(&self, weight: &mut Weight) {
        self.missing.weigh(weight);
        self.extra.weigh(weight);
    }
}

pub fn reversed(op: LineOp) -> LineOp {
    LineOp {
        change: match op.change {
            LineChange::Insert => LineChange::Delete,
            LineChange::Delete => LineChange::Insert,
        },
        ..op
    }
}

// Where the range is after the move, as Excel moves a sqref: lines inserted inside a range
// join it. `None` when nothing of it is left on the sheet.
pub fn shifted(range: Range, op: LineOp) -> Option<Range> {
    let (start, end) = (range.start, range.end);
    match op.axis {
        LineAxis::Row => {
            let (first, last) =
                shifted_lines(start.row.get(), end.row.get(), RowIdx::LAST.get(), op)?;
            Some(Range::new(
                CellPos::new(RowIdx::new(first)?, start.col),
                CellPos::new(RowIdx::new(last)?, end.col),
            ))
        }
        LineAxis::Column => {
            let (first, last) = shifted_lines(
                u32::from(start.col.get()),
                u32::from(end.col.get()),
                u32::from(ColIdx::LAST.get()),
                op,
            )?;
            Some(Range::new(
                CellPos::new(start.row, ColIdx::new(u16::try_from(first).ok()?)?),
                CellPos::new(end.row, ColIdx::new(u16::try_from(last).ok()?)?),
            ))
        }
    }
}

fn spans_axis(range: Range, axis: LineAxis) -> bool {
    match axis {
        LineAxis::Row => range.start.row == RowIdx::default() && range.end.row == RowIdx::LAST,
        LineAxis::Column => range.start.col == ColIdx::default() && range.end.col == ColIdx::LAST,
    }
}

fn shifted_lines(first: u32, last: u32, edge: u32, op: LineOp) -> Option<(u32, u32)> {
    let (at, count) = (op.at, op.count);
    let gone = at.saturating_add(count);
    let (first, last) = match op.change {
        LineChange::Insert => {
            let after = |line: u32| match line < at {
                true => line,
                false => line.saturating_add(count),
            };
            (after(first), after(last).min(edge))
        }
        LineChange::Delete => {
            let first = match first < at {
                true => first,
                false => first.max(gone) - count,
            };
            let last = match last < at {
                true => last,
                false if last < gone => at.checked_sub(1)?,
                false => last - count,
            };
            (first, last)
        }
    };
    (first <= last).then_some((first, last))
}

// The last range of `above` over the columns that reaches `row`; `row` only grows, so those
// above it go.
fn last_above(
    above: &mut BTreeMap<u16, (u16, u32)>,
    row: u32,
    c1: u16,
    c2: u16,
) -> Option<(u16, u16, u32)> {
    loop {
        let (&first, &(last, bottom)) = above.range(..=c2).next_back()?;
        if last < c1 {
            return None;
        }
        if bottom >= row {
            return Some((first, last, bottom));
        }
        above.remove(&first);
    }
}

fn hull_of(a: Range, b: Range) -> Range {
    Range::new(
        CellPos::new(a.start.row.min(b.start.row), a.start.col.min(b.start.col)),
        CellPos::new(a.end.row.max(b.end.row), a.end.col.max(b.end.col)),
    )
}

fn fill_hulls(ranges: &[Range], hulls: &mut [Range]) -> Option<Range> {
    let middle = ranges.len() / 2;
    let own = *ranges.get(middle)?;
    let before = fill_hulls(&ranges[..middle], &mut hulls[..middle]);
    let after = fill_hulls(&ranges[middle + 1..], &mut hulls[middle + 1..]);
    let hull = [before, after].into_iter().flatten().fold(own, hull_of);
    hulls[middle] = hull;
    Some(hull)
}

fn meets(ranges: &[Range], hulls: &[Range], area: Range) -> bool {
    let middle = ranges.len() / 2;
    if !hulls.get(middle).is_some_and(|hull| hull.intersects(&area)) {
        return false;
    }
    ranges[middle].intersects(&area)
        || meets(&ranges[..middle], &hulls[..middle], area)
        || meets(&ranges[middle + 1..], &hulls[middle + 1..], area)
}

fn collect_meeting(ranges: &[Range], hulls: &[Range], area: Range, found: &mut Vec<Range>) {
    let middle = ranges.len() / 2;
    if !hulls.get(middle).is_some_and(|hull| hull.intersects(&area)) {
        return;
    }
    collect_meeting(&ranges[..middle], &hulls[..middle], area, found);
    if ranges[middle].intersects(&area) {
        found.push(ranges[middle]);
    }
    collect_meeting(&ranges[middle + 1..], &hulls[middle + 1..], area, found);
}

// `cuts` come sorted by first row, so a piece above one cut is above those after it.
fn subtract_sorted(area: Range, cuts: &[Range], kept: &mut Vec<Range>) {
    let mut open = vec![area];
    for cut in cuts {
        let mut left = Vec::new();
        for piece in open {
            if piece.end.row < cut.start.row {
                kept.push(piece);
            } else {
                cut_out(piece, *cut, &mut left);
            }
        }
        open = left;
    }
    kept.append(&mut open);
}

pub fn cut_out(area: Range, cut: Range, left: &mut Vec<Range>) {
    let Some(hit) = area.intersection(&cut) else {
        left.push(area);
        return;
    };
    let (r1, c1) = (area.start.row.get(), area.start.col.get());
    let (r2, c2) = (area.end.row.get(), area.end.col.get());
    let (h1, k1) = (hit.start.row.get(), hit.start.col.get());
    let (h2, k2) = (hit.end.row.get(), hit.end.col.get());
    if r1 < h1 {
        left.extend(rect(r1, c1, h1 - 1, c2));
    }
    if c1 < k1 {
        left.extend(rect(h1, c1, h2, k1 - 1));
    }
    if k2 < c2 {
        left.extend(rect(h1, k2 + 1, h2, c2));
    }
    if h2 < r2 {
        left.extend(rect(h2 + 1, c1, r2, c2));
    }
}

fn rect(r1: u32, c1: u16, r2: u32, c2: u16) -> Option<Range> {
    Some(Range::new(
        CellPos::new(RowIdx::new(r1)?, ColIdx::new(c1)?),
        CellPos::new(RowIdx::new(r2)?, ColIdx::new(c2)?),
    ))
}

// Joins runs down each column first and equal runs side by side next, so a block of cells
// becomes one range whatever order it came in.
fn merged(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_unstable_by_key(|r| (r.start.col, r.end.col, r.start.row, r.end.row));
    let mut ranges = join_neighbours(ranges);
    ranges.sort_unstable_by_key(|r| (r.start.row, r.end.row, r.start.col, r.end.col));
    let mut ranges = join_neighbours(ranges);
    ranges.sort_unstable_by_key(|r| (r.start.row, r.start.col, r.end.row, r.end.col));
    ranges
}

fn join_neighbours(ranges: Vec<Range>) -> Vec<Range> {
    let mut joined: Vec<Range> = Vec::new();
    for range in ranges {
        match joined.last_mut() {
            Some(last) if joins_exactly(*last, range) => *last = hull_of(*last, range),
            _ => joined.push(range),
        }
    }
    joined
}

// Whether the hull of both holds no cell outside them.
fn joins_exactly(a: Range, b: Range) -> bool {
    let holds =
        |outer: Range, inner: Range| outer.contains(inner.start) && outer.contains(inner.end);
    if holds(a, b) || holds(b, a) {
        return true;
    }
    let same_columns = a.start.col == b.start.col && a.end.col == b.end.col;
    let same_rows = a.start.row == b.start.row && a.end.row == b.end.row;
    let rows_touch =
        a.start.row.get() <= b.end.row.get() + 1 && b.start.row.get() <= a.end.row.get() + 1;
    let columns_touch =
        a.start.col.get() <= b.end.col.get() + 1 && b.start.col.get() <= a.end.col.get() + 1;
    (same_columns && rows_touch) || (same_rows && columns_touch)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn set(text: &str) -> RangeSet {
        RangeSet::of(
            text.split_whitespace()
                .map(|range| Range::parse_a1(range).unwrap()),
        )
    }

    fn text(set: &RangeSet) -> String {
        set.iter()
            .map(|range| range.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn cells_of(ranges: impl IntoIterator<Item = Range>) -> BTreeSet<(u32, u16)> {
        let mut cells = BTreeSet::new();
        for range in ranges {
            cells.extend(range.positions().map(|pos| (pos.row.get(), pos.col.get())));
        }
        cells
    }

    #[test]
    fn a_block_of_cells_becomes_one_range() {
        assert_eq!(text(&set("A1 C1 A2 C2 A3 C3")), "A1:A3 C1:C3");
        assert_eq!(text(&set("B2 A1 B1 A2")), "A1:B2");
        assert_eq!(text(&set("A1:A3 A2 B2")), "A1:A3 B2");
    }

    #[test]
    fn many_cuts_in_one_tall_range_leave_the_cells_between() {
        let mut column = set("A1:A200000");
        let cuts =
            RangeSet::of((0..100_000).map(|row| {
                Range::single(CellPos::new(RowIdx::clamped(row * 2), ColIdx::clamped(0)))
            }));
        assert_eq!(column.take(&cuts).len(), 100_000);
        assert_eq!(column.len(), 100_000);
        assert!(column.contains(CellPos::parse_a1("A2").unwrap()));
        assert!(!column.contains(CellPos::parse_a1("A3").unwrap()));
        assert!(column.take(&cuts).is_empty());
    }

    #[test]
    fn ranges_that_overlap_are_split_once_whatever_cuts_them() {
        let overlapping = (0..1_000).filter_map(|index: u16| {
            rect(
                u32::from(index),
                index,
                48_000 + u32::from(index),
                1_000 + index,
            )
        });
        let (mut held, _) = RangeSet::disjoint(overlapping, 65_536);
        let before = held.len();
        let cuts = RangeSet::of((0..24_000).filter_map(|row| rect(row * 2, 999, row * 2, 999)));
        assert_eq!(held.take(&cuts).len(), 24_000);
        assert!(held.len() <= before + 4 * 24_000);
    }

    #[test]
    fn what_does_not_fit_is_returned_beside_what_is_kept() {
        let parsed = |text: &str| set(text).iter().collect::<Vec<_>>();
        let (kept, rest) = RangeSet::disjoint(parsed("A1 C1 E1"), 2);
        assert_eq!(text(&kept), "A1 C1");
        assert_eq!(rest, parsed("E1"));
        let (kept, rest) = RangeSet::disjoint(parsed("A1:C3 B2:D4"), 1);
        assert_eq!(text(&kept), "A1:C3");
        assert_eq!(rest, parsed("B2:D4"));
        let (kept, rest) = RangeSet::disjoint(parsed("A1:C3 B2:D4"), 9);
        assert_eq!(text(&kept), "A1:C3 D2:D4 B4:C4");
        assert!(rest.is_empty());
    }

    fn rows(change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis: LineAxis::Row,
            change,
            at,
            count,
        }
    }

    #[test]
    fn a_move_back_restores_what_the_edge_took_and_parts_what_it_joined() {
        for (text, op) in [
            ("A1048575:B1048576 A1", rows(LineChange::Insert, 0, 1)),
            ("A1:A2 A5:A6 C3:C9 D3", rows(LineChange::Delete, 2, 2)),
            ("A1:A1048575 C2:C1048576", rows(LineChange::Insert, 4, 1)),
            ("A1:A1048575 C2:C1048576", rows(LineChange::Delete, 0, 1)),
            ("A1:B1048576", rows(LineChange::Delete, 0, 3)),
        ] {
            let before = set(text);
            let mut held = before.clone();
            let left = held.move_lines(op, &MoveLeft::default());
            let moved = held.clone();
            let left = held.move_lines(reversed(op), &left);
            assert!(same_cells(&held, &before), "{text}");
            held.move_lines(op, &left);
            assert!(same_cells(&held, &moved), "{text}");
        }
    }

    fn same_cells(a: &RangeSet, b: &RangeSet) -> bool {
        let within = |inner: &RangeSet, outer: &RangeSet| {
            let mut left = inner.clone();
            left.take(outer);
            left.is_empty()
        };
        within(a, b) && within(b, a)
    }

    #[test]
    fn a_move_keeps_nothing_of_the_ranges_it_only_shifts() {
        let mut held = set("A1:B1000 D5 F900:F1000");
        for op in [
            rows(LineChange::Insert, 2, 1),
            rows(LineChange::Delete, 2, 1),
            rows(LineChange::Delete, 100, 9),
        ] {
            let left = held.move_lines(op, &MoveLeft::default());
            assert!(left.missing.is_empty() && left.extra.is_empty());
        }
    }

    fn moved(text: &str, axis: LineAxis, change: LineChange, at: u32, count: u32) -> String {
        self::text(&set(text).shifted(LineOp {
            axis,
            change,
            at,
            count,
        }))
    }

    #[test]
    fn inserted_lines_push_ranges_and_grow_those_around_them() {
        let insert = |text, at, count| moved(text, LineAxis::Row, LineChange::Insert, at, count);
        assert_eq!(insert("A3", 1, 2), "A5");
        assert_eq!(insert("A3", 2, 1), "A4");
        assert_eq!(insert("A3", 3, 1), "A3");
        assert_eq!(insert("A1:A3", 1, 2), "A1:A5");
        assert_eq!(insert("A1048575:A1048576", 0, 1), "A1048576");
        assert_eq!(insert("A1048576", 0, 1), "");
        assert_eq!(
            moved("B2:C2", LineAxis::Column, LineChange::Insert, 2, 1),
            "B2:D2"
        );
        assert_eq!(
            moved("XFC1:XFD1", LineAxis::Column, LineChange::Insert, 0, 1),
            "XFD1"
        );
    }

    #[test]
    fn deleted_lines_pull_ranges_and_shrink_those_they_cut() {
        let delete = |text, at, count| moved(text, LineAxis::Row, LineChange::Delete, at, count);
        assert_eq!(delete("A3", 0, 1), "A2");
        assert_eq!(delete("A3", 2, 1), "");
        assert_eq!(delete("A1", 0, 1), "");
        assert_eq!(delete("A3", 3, 1), "A3");
        assert_eq!(delete("A2:A5", 2, 2), "A2:A3");
        assert_eq!(delete("A2:A5", 0, 3), "A1:A2");
        assert_eq!(delete("A2:A5", 4, 9), "A2:A4");
        assert_eq!(
            moved("B2:D2", LineAxis::Column, LineChange::Delete, 0, 2),
            "A2:B2"
        );
    }

    fn ranges() -> impl Strategy<Value = Vec<Range>> {
        prop::collection::vec((0u32..12, 0u16..8, 0u32..4, 0u16..4), 0..14).prop_map(|areas| {
            areas
                .into_iter()
                .filter_map(|(row, col, rows, cols)| rect(row, col, row + rows, col + cols))
                .collect()
        })
    }

    fn line_op() -> impl Strategy<Value = LineOp> {
        (any::<bool>(), any::<bool>(), 0u32..16, 1u32..5).prop_map(|(row, insert, at, count)| {
            LineOp {
                axis: if row { LineAxis::Row } else { LineAxis::Column },
                change: if insert {
                    LineChange::Insert
                } else {
                    LineChange::Delete
                },
                at,
                count,
            }
        })
    }

    proptest! {
        #[test]
        fn a_move_undone_and_redone_holds_the_same_cells(held in ranges(), op in line_op()) {
            let (before, _) = RangeSet::disjoint(held, 1_000);
            let mut set = before.clone();
            let left = set.move_lines(op, &MoveLeft::default());
            let moved = set.clone();
            let left = set.move_lines(reversed(op), &left);
            prop_assert_eq!(cells_of(set.iter()), cells_of(before.iter()));
            let left = set.move_lines(op, &left);
            prop_assert_eq!(cells_of(set.iter()), cells_of(moved.iter()));
            set.move_lines(reversed(op), &left);
            prop_assert_eq!(cells_of(set.iter()), cells_of(before.iter()));
        }

        #[test]
        fn disjoint_ranges_hold_the_same_cells_once(held in ranges(), most in 0usize..40) {
            let (kept, rest) = RangeSet::disjoint(held.clone(), most);
            prop_assert!(kept.len() <= most);
            let total: u64 = kept.iter().map(|range| range.cell_count()).sum();
            prop_assert_eq!(total, cells_of(kept.iter()).len() as u64);
            prop_assert_eq!(cells_of(kept.iter().chain(rest)), cells_of(held));
        }

        #[test]
        fn a_set_holds_what_a_plain_set_of_cells_holds(held in ranges(), cut in ranges()) {
            let held_set = RangeSet::of(held.clone());
            let cut_set = RangeSet::of(cut.clone());
            let held_cells = cells_of(held);
            let cut_cells = cells_of(cut);
            prop_assert_eq!(&cells_of(held_set.iter()), &held_cells);
            for pos in rect(0, 0, 17, 13).unwrap().positions() {
                prop_assert_eq!(
                    held_set.contains(pos),
                    held_cells.contains(&(pos.row.get(), pos.col.get()))
                );
            }
            let mut left = held_set.clone();
            let taken = left.take(&cut_set);
            let expected: BTreeSet<_> = held_cells.intersection(&cut_cells).copied().collect();
            prop_assert_eq!(cells_of(taken.iter()), expected);
            let expected: BTreeSet<_> = held_cells.difference(&cut_cells).copied().collect();
            prop_assert_eq!(cells_of(left.iter()), expected);
            let expected: BTreeSet<_> = held_cells.union(&cut_cells).copied().collect();
            prop_assert_eq!(cells_of(held_set.joined(&cut_set).iter()), expected);
        }
    }
}
