use ironcalc::base::types::{Workbook, Worksheet};
use zenkai_types::{
    CellPos, ColIdx, LineAxis, LineChange, LineOp, MAX_COLS, MAX_ROWS, Range, RowIdx,
};

use crate::table_headers::header_matches_at;
use crate::table_shift::CarriedTable;

pub(crate) fn shift_index(
    index: u32,
    at: u32,
    count: u32,
    change: LineChange,
    limit: u32,
) -> Option<u32> {
    match change {
        LineChange::Insert => {
            if index >= at {
                index.checked_add(count).filter(|&moved| moved < limit)
            } else {
                Some(index)
            }
        }
        LineChange::Delete => {
            let end = at.saturating_add(count);
            if index < at {
                Some(index)
            } else if index >= end {
                Some(index - count)
            } else {
                None
            }
        }
    }
}

pub(crate) fn shift_span(
    first: u32,
    last: u32,
    at: u32,
    count: u32,
    change: LineChange,
    limit: u32,
) -> Option<(u32, u32)> {
    if count == 0 {
        return Some((first, last));
    }
    match change {
        LineChange::Insert => {
            let edge = limit.checked_sub(1)?;
            if at <= first {
                let nf = first.checked_add(count).filter(|&v| v <= edge)?;
                let nl = last.saturating_add(count).min(edge);
                Some((nf, nl))
            } else if at <= last {
                let nl = last.saturating_add(count).min(edge);
                Some((first, nl))
            } else {
                Some((first, last))
            }
        }
        LineChange::Delete => {
            let del_last = at.saturating_add(count).saturating_sub(1);
            if at <= first && del_last >= last {
                return None;
            }
            let nf = shift_index(first, at, count, change, limit).unwrap_or(at);
            let nl =
                shift_index(last, at, count, change, limit).unwrap_or_else(|| at.saturating_sub(1));
            (nf <= nl && nl < limit).then_some((nf, nl))
        }
    }
}

pub(crate) fn shift_pair(
    a: u32,
    b: u32,
    at: u32,
    count: u32,
    change: LineChange,
    limit: u32,
) -> Option<(u32, u32)> {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let (nlo, nhi) = shift_span(lo, hi, at, count, change, limit)?;
    Some(if a <= b { (nlo, nhi) } else { (nhi, nlo) })
}

pub(crate) fn shift_table_range(
    range: Range,
    header_rows: u32,
    totals_rows: u32,
    op: LineOp,
) -> Option<Range> {
    if header_rows > 1 || totals_rows > 1 || header_rows + totals_rows >= range.rows() {
        return None;
    }
    if op.count == 0 {
        return Some(range);
    }
    let r1 = range.start.row.get();
    let r2 = range.end.row.get();
    let c1 = u32::from(range.start.col.get());
    let c2 = u32::from(range.end.col.get());
    let max_cols = u32::from(MAX_COLS);
    match (op.axis, op.change) {
        (LineAxis::Row, LineChange::Insert) => {
            let (nr1, nr2) = if op.at <= r1 {
                (r1.checked_add(op.count)?, r2.checked_add(op.count)?)
            } else if op.at <= r2 {
                (r1, r2.checked_add(op.count)?)
            } else {
                (r1, r2)
            };
            if nr2 >= MAX_ROWS {
                return None;
            }
            Some(Range::new(
                CellPos::new(RowIdx::new(nr1)?, range.start.col),
                CellPos::new(RowIdx::new(nr2)?, range.end.col),
            ))
        }
        (LineAxis::Row, LineChange::Delete) => {
            let del_first = op.at;
            let del_last = op.at.saturating_add(op.count).saturating_sub(1);
            if del_first > r2 {
                return Some(range);
            }
            if del_last < r1 {
                let nr1 = r1.checked_sub(op.count)?;
                let nr2 = r2.checked_sub(op.count)?;
                return Some(Range::new(
                    CellPos::new(RowIdx::new(nr1)?, range.start.col),
                    CellPos::new(RowIdx::new(nr2)?, range.end.col),
                ));
            }
            if header_rows > 0 && del_first < r1 + header_rows && del_last >= r1 {
                return None;
            }
            if totals_rows > 0 && del_first <= r2 && del_last >= r2 + 1 - totals_rows {
                return None;
            }
            let data_first = r1 + header_rows;
            let data_last = r2 - totals_rows;
            let ov_start = del_first.max(data_first);
            let ov_end = del_last.min(data_last);
            let deleted_data = if ov_start <= ov_end {
                ov_end - ov_start + 1
            } else {
                0
            };
            let remaining_data = (data_last - data_first + 1).checked_sub(deleted_data)?;
            if remaining_data == 0 {
                return None;
            }
            let map_row = |row: u32| -> Option<u32> {
                if row < del_first {
                    Some(row)
                } else if row > del_last {
                    Some(row - op.count)
                } else {
                    None
                }
            };
            let nr1 = map_row(r1).unwrap_or(del_first);
            let nr2 = map_row(r2).unwrap_or(del_first.checked_sub(1)?);
            if nr1 > nr2 {
                return None;
            }
            Some(Range::new(
                CellPos::new(RowIdx::new(nr1)?, range.start.col),
                CellPos::new(RowIdx::new(nr2)?, range.end.col),
            ))
        }
        (LineAxis::Column, LineChange::Insert) => {
            if op.at <= c1 {
                let nc1 = c1.checked_add(op.count)?;
                let nc2 = c2.checked_add(op.count)?;
                if nc2 >= max_cols {
                    return None;
                }
                Some(Range::new(
                    CellPos::new(range.start.row, ColIdx::new(u16::try_from(nc1).ok()?)?),
                    CellPos::new(range.end.row, ColIdx::new(u16::try_from(nc2).ok()?)?),
                ))
            } else if op.at > c2 {
                Some(range)
            } else {
                None
            }
        }
        (LineAxis::Column, LineChange::Delete) => {
            let (nc1, nc2) = shift_span(c1, c2, op.at, op.count, op.change, max_cols)?;
            Some(Range::new(
                CellPos::new(range.start.row, ColIdx::new(u16::try_from(nc1).ok()?)?),
                CellPos::new(range.end.row, ColIdx::new(u16::try_from(nc2).ok()?)?),
            ))
        }
    }
}

// Sorted bounding-box tree for sub-quadratic overlap checks among tables and merges.
struct RangeIndex {
    entries: Vec<(Range, usize)>,
    hulls: Vec<Range>,
}

impl RangeIndex {
    fn new(mut entries: Vec<(Range, usize)>) -> RangeIndex {
        entries.sort_unstable_by_key(|(range, id)| {
            (
                range.start.row,
                range.start.col,
                range.end.row,
                range.end.col,
                *id,
            )
        });
        let mut hulls: Vec<Range> = entries.iter().map(|(range, _)| *range).collect();
        fill_hulls(&entries, &mut hulls);
        RangeIndex { entries, hulls }
    }

    fn meets(&self, target: Range) -> bool {
        meets_index(&self.entries, &self.hulls, target, None)
    }

    fn meets_other(&self, target: Range, skip_id: usize) -> bool {
        meets_index(&self.entries, &self.hulls, target, Some(skip_id))
    }
}

fn hull_of(a: Range, b: Range) -> Range {
    Range::new(
        CellPos::new(a.start.row.min(b.start.row), a.start.col.min(b.start.col)),
        CellPos::new(a.end.row.max(b.end.row), a.end.col.max(b.end.col)),
    )
}

fn fill_hulls(entries: &[(Range, usize)], hulls: &mut [Range]) -> Option<Range> {
    let middle = entries.len() / 2;
    let (own, _) = *entries.get(middle)?;
    let before = fill_hulls(&entries[..middle], &mut hulls[..middle]);
    let after = fill_hulls(&entries[middle + 1..], &mut hulls[middle + 1..]);
    let hull = [before, after].into_iter().flatten().fold(own, hull_of);
    hulls[middle] = hull;
    Some(hull)
}

fn meets_index(
    entries: &[(Range, usize)],
    hulls: &[Range],
    target: Range,
    skip_id: Option<usize>,
) -> bool {
    let middle = entries.len() / 2;
    if !hulls
        .get(middle)
        .is_some_and(|hull| hull.intersects(&target))
    {
        return false;
    }
    let (range, id) = entries[middle];
    (skip_id != Some(id) && range.intersects(&target))
        || meets_index(&entries[..middle], &hulls[..middle], target, skip_id)
        || meets_index(
            &entries[middle + 1..],
            &hulls[middle + 1..],
            target,
            skip_id,
        )
}

fn merged_ranges(sheet: &Worksheet) -> Option<Vec<Range>> {
    sheet
        .merge_cells
        .iter()
        .map(|text| Range::parse_a1(text))
        .collect()
}

pub(crate) fn mark_range_conflicts(
    candidates: &[Option<CarriedTable>],
    sheet: &Worksheet,
    drop_flags: &mut [bool],
) {
    let present: Vec<(Range, usize)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, cand)| cand.as_ref().map(|table| (table.range, i)))
        .collect();
    if present.len() > 1 {
        let index = RangeIndex::new(present.clone());
        for (range, i) in &present {
            if index.meets_other(*range, *i) {
                drop_flags[*i] = true;
            }
        }
    }
    match merged_ranges(sheet) {
        Some(merges) if !merges.is_empty() => {
            let merge_index = RangeIndex::new(
                merges
                    .into_iter()
                    .enumerate()
                    .map(|(i, range)| (range, i))
                    .collect(),
            );
            for (range, i) in present {
                if merge_index.meets(range) {
                    drop_flags[i] = true;
                }
            }
        }
        Some(_) => {}
        None => drop_flags.fill(true),
    }
}

pub(crate) fn tables_valid_on_sheet(
    tables: &[CarriedTable],
    book: &Workbook,
    sheet: &Worksheet,
) -> bool {
    if tables.is_empty() {
        return true;
    }
    let Some(merges) = merged_ranges(sheet) else {
        return false;
    };
    let merge_index = (!merges.is_empty()).then(|| {
        RangeIndex::new(
            merges
                .into_iter()
                .enumerate()
                .map(|(i, range)| (range, i))
                .collect(),
        )
    });
    for table in tables {
        if !header_matches_at(book, sheet, table.range, table.header_rows, &table.columns) {
            return false;
        }
        if merge_index
            .as_ref()
            .is_some_and(|index| index.meets(table.range))
        {
            return false;
        }
    }
    if tables.len() > 1 {
        let table_index = RangeIndex::new(
            tables
                .iter()
                .enumerate()
                .map(|(i, table)| (table.range, i))
                .collect(),
        );
        for (i, table) in tables.iter().enumerate() {
            if table_index.meets_other(table.range, i) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, LineAxis, LineChange, LineOp, Range, RowIdx};

    use super::{RangeIndex, shift_table_range};

    fn r(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn op(axis: LineAxis, change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis,
            change,
            at,
            count,
        }
    }

    #[test]
    fn row_inserts_shift_above_grow_inside_and_ignore_below() {
        let base = r("B3:D7");
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 0, 2)),
            Some(r("B5:D9"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 2, 1)),
            Some(r("B4:D8"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 3, 2)),
            Some(r("B3:D9"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 6, 1)),
            Some(r("B3:D8"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 7, 3)),
            Some(base)
        );
    }

    #[test]
    fn row_deletes_shift_shrink_or_fallback_when_header_totals_or_all_data_go() {
        let base = r("B3:D7");
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 0, 2)),
            Some(r("B1:D5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 4, 1)),
            Some(r("B3:D6"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 7, 2)),
            Some(base)
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 2, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 6, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 3, 3)),
            None
        );
        assert_eq!(
            shift_table_range(
                r("B3:D6"),
                1,
                0,
                op(LineAxis::Row, LineChange::Delete, 4, 5)
            ),
            Some(r("B3:D4"))
        );
    }

    #[test]
    fn column_changes_shift_left_ignore_right_and_resize_inside() {
        let base = r("C2:E5");
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 0, 2)),
            Some(r("E2:G5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 2, 1)),
            Some(r("D2:F5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 5, 2)),
            Some(base)
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 3, 1)),
            Some(r("C2:F5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 4, 2)),
            Some(r("C2:G5"))
        );
        for (at, count) in [(1, 16_380), (4, 16_380)] {
            assert_eq!(
                shift_table_range(
                    base,
                    1,
                    0,
                    op(LineAxis::Column, LineChange::Insert, at, count)
                ),
                None
            );
        }
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Delete, 0, 2)),
            Some(r("A2:C5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Delete, 5, 2)),
            Some(base)
        );
        for (at, count, left) in [
            (2, 1, "C2:D5"),
            (3, 1, "C2:D5"),
            (4, 1, "C2:D5"),
            (1, 2, "B2:C5"),
            (3, 5, "C2:C5"),
        ] {
            assert_eq!(
                shift_table_range(
                    base,
                    1,
                    0,
                    op(LineAxis::Column, LineChange::Delete, at, count)
                ),
                Some(r(left)),
                "{count} columns from {at}"
            );
        }
        for (at, count) in [(2, 3), (0, 9)] {
            assert_eq!(
                shift_table_range(
                    base,
                    1,
                    0,
                    op(LineAxis::Column, LineChange::Delete, at, count)
                ),
                None
            );
        }
    }

    #[test]
    fn range_index_detects_only_overlapping_ranges_across_many_tables() {
        let mut entries = Vec::new();
        for row_band in 0u32..50 {
            for col_band in 0u16..40 {
                let start = CellPos::new(
                    RowIdx::new(row_band * 10).unwrap(),
                    ColIdx::new(col_band * 5).unwrap(),
                );
                let end = CellPos::new(
                    RowIdx::new(row_band * 10 + 4).unwrap(),
                    ColIdx::new(col_band * 5 + 2).unwrap(),
                );
                entries.push((Range::new(start, end), entries.len()));
            }
        }
        let disjoint = RangeIndex::new(entries.clone());
        for &(range, id) in &entries {
            assert!(!disjoint.meets_other(range, id));
        }

        let collider_id = entries.len();
        let target_id = 123;
        let collider = entries[target_id].0;
        entries.push((collider, collider_id));
        let with_overlap = RangeIndex::new(entries.clone());
        let overlapped: Vec<usize> = entries
            .iter()
            .filter(|&&(range, id)| with_overlap.meets_other(range, id))
            .map(|&(_, id)| id)
            .collect();
        assert_eq!(overlapped, vec![target_id, collider_id]);
        assert!(with_overlap.meets(collider));
        assert!(!with_overlap.meets(r("A6:C8")));
    }
}
