#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};

use zenkai_types::{CellPos, ColIdx, LineAxis, Range, RowIdx, SheetId};

const MAX_IGNORED_RANGES: usize = 65_536;

#[derive(Clone, Debug)]
pub struct IgnoreOp {
    pub sheet: SheetId,
    pub id: u32,
    pub cells: Vec<CellPos>,
    pub persistent: bool,
    model_depth: usize,
}

#[derive(Clone, Debug, Default)]
pub struct IgnoredNumbers {
    file: HashMap<u32, Vec<Range>>,
    carried: HashMap<u32, Vec<String>>,
    session: HashSet<(u32, CellPos)>,
    undo: Vec<IgnoreOp>,
    redo: Vec<IgnoreOp>,
    transient_step: bool,
    model_depth: usize,
}

impl IgnoredNumbers {
    pub fn from_parts(parts: impl IntoIterator<Item = (u32, Vec<String>)>) -> IgnoredNumbers {
        let mut ignored = IgnoredNumbers::default();
        let mut total = 0;
        for (id, sqrefs) in parts {
            let mut ranges = Vec::new();
            let mut carry = Vec::new();
            for sqref in &sqrefs {
                for token in sqref.split_ascii_whitespace() {
                    match Range::parse_a1(token) {
                        Some(range) if !token.contains('$') => ranges.push(range),
                        Some(range) => {
                            ranges.push(range);
                            carry.push(token.to_string());
                        }
                        None => carry.push(token.to_string()),
                    }
                }
            }
            let mut merged = merge_ranges(ranges);
            if total + merged.len() > MAX_IGNORED_RANGES {
                let keep = MAX_IGNORED_RANGES.saturating_sub(total);
                if keep < merged.len() {
                    tracing::warn!(
                        sheet = id,
                        kept = keep,
                        "too many ignored errors to keep; the rest stay until ignored again"
                    );
                    for extra in merged.drain(keep..) {
                        carry.push(extra.to_string());
                    }
                }
            }
            total += merged.len();
            if !merged.is_empty() {
                ignored.file.insert(id, merged);
            }
            if !carry.is_empty() {
                ignored.carried.insert(id, carry);
            }
        }
        ignored
    }

    pub fn is_ignored(&self, id: u32, pos: CellPos) -> bool {
        if self.session.contains(&(id, pos)) {
            return true;
        }
        self.file
            .get(&id)
            .is_some_and(|ranges| ranges.iter().any(|range| range.contains(pos)))
    }

    // Ignores live beside the model's history, so each remembers how many model steps
    // preceded it; undo and redo interleave the two by that depth. A model depth that
    // moved without an undo or redo here means a new edit, which empties the redo side.
    pub fn sync(&mut self, model_depth: usize) {
        if model_depth != self.model_depth {
            self.redo.clear();
            self.model_depth = model_depth;
        }
    }

    pub fn add(
        &mut self,
        sheet: SheetId,
        id: u32,
        cells: Vec<CellPos>,
        persistent: bool,
        model_depth: usize,
    ) {
        if cells.is_empty() {
            return;
        }
        self.sync(model_depth);
        if persistent {
            let entry = self.file.entry(id).or_default();
            entry.extend(cells.iter().map(|pos| Range::single(*pos)));
            *entry = merge_ranges(std::mem::take(entry));
        } else {
            self.session.extend(cells.iter().map(|pos| (id, *pos)));
        }
        self.redo.clear();
        self.undo.push(IgnoreOp {
            sheet,
            id,
            cells,
            persistent,
            model_depth,
        });
        self.transient_step = false;
    }

    pub fn pop_undo(&mut self, model_depth: usize) -> Option<IgnoreOp> {
        self.sync(model_depth);
        if self.undo.last()?.model_depth < model_depth {
            return None;
        }
        let op = self.undo.pop()?;
        self.remove(&op);
        self.redo.push(op.clone());
        self.transient_step = !op.persistent;
        Some(op)
    }

    pub fn pop_redo(&mut self, model_depth: usize) -> Option<IgnoreOp> {
        self.sync(model_depth);
        if self.redo.last()?.model_depth > model_depth {
            return None;
        }
        let op = self.redo.pop()?;
        self.apply(&op);
        self.undo.push(op.clone());
        self.transient_step = !op.persistent;
        Some(op)
    }

    pub fn edited(&mut self, id: u32, range: Range) -> bool {
        let mut changed = false;
        if let Some(ranges) = self.file.remove(&id) {
            let mut kept = Vec::new();
            for area in ranges {
                let pieces = subtract(area, range);
                if pieces.len() != 1 || pieces.first() != Some(&area) {
                    changed = true;
                }
                kept.extend(pieces);
            }
            if !kept.is_empty() {
                self.file.insert(id, kept);
            } else {
                changed = true;
            }
        }
        let before = self.session.len();
        self.session
            .retain(|(cell_id, pos)| *cell_id != id || !range.contains(*pos));
        changed = changed || self.session.len() != before;
        // A cleared ignore leaves no stale undo behind: an undo past it would pop a
        // side step that changes nothing instead of the edit it should replay.
        for op in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if op.id == id {
                let before = op.cells.len();
                op.cells.retain(|pos| !range.contains(*pos));
                changed = changed || op.cells.len() != before;
            }
        }
        let before = self.undo.len() + self.redo.len();
        self.undo.retain(|op| !op.cells.is_empty());
        self.redo.retain(|op| !op.cells.is_empty());
        changed || self.undo.len() + self.redo.len() != before
    }

    pub fn clear_sheet(&mut self, id: u32) {
        self.file.remove(&id);
        self.carried.remove(&id);
        self.session.retain(|(cell_id, _)| *cell_id != id);
    }

    pub fn prune(&mut self, id: u32, cells: &[CellPos]) -> bool {
        if cells.is_empty() {
            return false;
        }
        let mut changed = false;
        if let Some(ranges) = self.file.remove(&id) {
            let mut kept = ranges;
            for pos in cells {
                let cut = Range::single(*pos);
                let mut next = Vec::new();
                for area in kept {
                    let pieces = subtract(area, cut);
                    if pieces.len() != 1 || pieces.first() != Some(&area) {
                        changed = true;
                    }
                    next.extend(pieces);
                }
                kept = next;
                if kept.is_empty() {
                    break;
                }
            }
            if !kept.is_empty() {
                self.file.insert(id, kept);
            } else {
                changed = true;
            }
        }
        for pos in cells {
            changed = self.session.remove(&(id, *pos)) || changed;
        }
        changed
    }

    pub fn shift_lines(&mut self, id: u32, axis: LineAxis, from: u32, count: u32, insert: bool) {
        if let Some(ranges) = self.file.remove(&id) {
            let moved: Vec<Range> = ranges
                .into_iter()
                .flat_map(|area| shift_range(area, axis, from, count, insert))
                .collect();
            if !moved.is_empty() {
                self.file.insert(id, merge_ranges(moved));
            }
        }
        // `from` is the 1-based Excel row or column the move starts at.
        let shift = |value: u32| -> Option<u32> {
            let one = value + 1;
            if insert {
                (one >= from).then(|| value + count)
            } else if one >= from && one < from + count {
                None
            } else if one >= from + count {
                Some(value - count)
            } else {
                Some(value)
            }
        };
        let shift_cell = |pos: CellPos| -> Option<CellPos> {
            let (row, col) = (pos.row.get(), u32::from(pos.col.get()));
            match axis {
                LineAxis::Row => shift(row)
                    .and_then(RowIdx::new)
                    .map(|row| CellPos::new(row, pos.col)),
                LineAxis::Column => shift(col)
                    .and_then(|col| ColIdx::new(u16::try_from(col).ok()?))
                    .map(|col| CellPos::new(pos.row, col)),
            }
        };
        let kept: HashSet<(u32, CellPos)> = self
            .session
            .iter()
            .filter(|(cell_id, _)| *cell_id != id)
            .copied()
            .chain(
                self.session
                    .iter()
                    .filter(|(cell_id, _)| *cell_id == id)
                    .filter_map(|(_, pos)| shift_cell(*pos).map(|pos| (id, pos))),
            )
            .collect();
        self.session = kept;
    }

    pub fn model_stepped(&mut self, model_depth: usize) {
        self.model_depth = model_depth;
    }

    pub fn take_transient_step(&mut self) -> bool {
        std::mem::replace(&mut self.transient_step, false)
    }

    pub fn clear_transient_step(&mut self) {
        self.transient_step = false;
    }

    pub fn sqref_for(&self, id: u32) -> String {
        let mut sqref = self
            .file
            .get(&id)
            .map(|ranges| sqref_of_ranges(ranges))
            .unwrap_or_default();
        if let Some(raw) = self.carried.get(&id) {
            for token in raw {
                if !sqref.is_empty() {
                    sqref.push(' ');
                }
                sqref.push_str(token);
            }
        }
        sqref
    }

    fn remove(&mut self, op: &IgnoreOp) {
        if op.persistent {
            if let Some(ranges) = self.file.remove(&op.id) {
                let mut kept = ranges;
                for pos in &op.cells {
                    let cut = Range::single(*pos);
                    kept = kept
                        .into_iter()
                        .flat_map(|area| subtract(area, cut))
                        .collect();
                    if kept.is_empty() {
                        break;
                    }
                }
                if !kept.is_empty() {
                    self.file.insert(op.id, kept);
                }
            }
        } else {
            for pos in &op.cells {
                self.session.remove(&(op.id, *pos));
            }
        }
    }

    fn apply(&mut self, op: &IgnoreOp) {
        if op.persistent {
            let entry = self.file.entry(op.id).or_default();
            entry.extend(op.cells.iter().map(|pos| Range::single(*pos)));
            *entry = merge_ranges(std::mem::take(entry));
        } else {
            self.session
                .extend(op.cells.iter().map(|pos| (op.id, *pos)));
        }
    }
}

fn rect(r1: u32, c1: u32, r2: u32, c2: u32) -> Option<Range> {
    if r1 > r2 || c1 > c2 {
        return None;
    }
    Some(Range::new(
        CellPos::new(RowIdx::new(r1)?, ColIdx::new(u16::try_from(c1).ok()?)?),
        CellPos::new(RowIdx::new(r2)?, ColIdx::new(u16::try_from(c2).ok()?)?),
    ))
}

fn merge_ranges(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_by_key(|range| {
        (
            range.start.row,
            range.start.col,
            range.end.row,
            range.end.col,
        )
    });
    ranges.dedup();
    let mut merged: Vec<Range> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut() {
            if let Some(joined) = exact_union(*last, range) {
                *last = joined;
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

fn exact_union(a: Range, b: Range) -> Option<Range> {
    if a == b {
        return Some(a);
    }
    if a.contains(b.start) && a.contains(b.end) {
        return Some(a);
    }
    if b.contains(a.start) && b.contains(a.end) {
        return Some(b);
    }
    if a.start.col == b.start.col && a.end.col == b.end.col {
        let (r1, r2) = (a.start.row.get(), a.end.row.get());
        let (r3, r4) = (b.start.row.get(), b.end.row.get());
        if r1 <= r4.saturating_add(1) && r3 <= r2.saturating_add(1) {
            let col = u32::from(a.start.col.get());
            let end_col = u32::from(a.end.col.get());
            return rect(r1.min(r3), col, r2.max(r4), end_col);
        }
        return None;
    }
    if a.start.row == b.start.row && a.end.row == b.end.row {
        let (c1, c2) = (u32::from(a.start.col.get()), u32::from(a.end.col.get()));
        let (c3, c4) = (u32::from(b.start.col.get()), u32::from(b.end.col.get()));
        if c1 <= c4.saturating_add(1) && c3 <= c2.saturating_add(1) {
            let row = a.start.row.get();
            let end_row = a.end.row.get();
            return rect(row, c1.min(c3), end_row, c2.max(c4));
        }
        return None;
    }
    None
}

fn subtract(area: Range, cut: Range) -> Vec<Range> {
    let Some(hit) = area.intersection(&cut) else {
        return vec![area];
    };
    let (r1, c1) = (area.start.row.get(), u32::from(area.start.col.get()));
    let (r2, c2) = (area.end.row.get(), u32::from(area.end.col.get()));
    let (h1, k1) = (hit.start.row.get(), u32::from(hit.start.col.get()));
    let (h2, k2) = (hit.end.row.get(), u32::from(hit.end.col.get()));
    let mut out = Vec::new();
    if r1 < h1 {
        out.push(rect(r1, c1, h1 - 1, c2));
    }
    if h2 < r2 {
        out.push(rect(h2 + 1, c1, r2, c2));
    }
    if c1 < k1 {
        out.push(rect(h1, c1, h2, k1 - 1));
    }
    if k2 < c2 {
        out.push(rect(h1, k2 + 1, h2, c2));
    }
    out.into_iter().flatten().collect()
}

fn shift_range(area: Range, axis: LineAxis, from: u32, count: u32, insert: bool) -> Vec<Range> {
    let (start, end) = match axis {
        LineAxis::Row => (area.start.row.get(), area.end.row.get()),
        LineAxis::Column => (
            u32::from(area.start.col.get()),
            u32::from(area.end.col.get()),
        ),
    };
    let place = |s: u32, e: u32| -> Option<Range> {
        match axis {
            LineAxis::Row => Some(Range::new(
                CellPos::new(RowIdx::new(s)?, area.start.col),
                CellPos::new(RowIdx::new(e)?, area.end.col),
            )),
            LineAxis::Column => Some(Range::new(
                CellPos::new(area.start.row, ColIdx::new(u16::try_from(s).ok()?)?),
                CellPos::new(area.end.row, ColIdx::new(u16::try_from(e).ok()?)?),
            )),
        }
    };
    let first = start + 1;
    let last = end + 1;
    if insert {
        if last < from {
            return vec![area];
        }
        if first >= from {
            return place(start + count, end + count).into_iter().collect();
        }
        let mut out = Vec::new();
        if start + 1 < from {
            out.extend(place(start, from - 2));
        }
        out.extend(place(from - 1 + count, end + count));
        return out;
    }
    if last < from {
        return vec![area];
    }
    if first >= from + count {
        return place(start - count, end - count).into_iter().collect();
    }
    let mut out = Vec::new();
    if first < from {
        out.extend(place(start, from - 2));
    }
    let after = from + count;
    if after <= last {
        out.extend(place(after - 1 - count, end - count));
    }
    out
}

pub fn sqref_of(cells: &[CellPos]) -> String {
    let mut by_column: HashMap<u16, Vec<u32>> = HashMap::new();
    for pos in cells {
        by_column
            .entry(pos.col.get())
            .or_default()
            .push(pos.row.get());
    }
    let mut parts = Vec::new();
    for (col, mut rows) in by_column {
        rows.sort_unstable();
        rows.dedup();
        let Some(column) = ColIdx::new(col) else {
            continue;
        };
        let mut start = rows[0];
        let mut previous = rows[0];
        for row in rows.into_iter().skip(1) {
            if row == previous + 1 {
                previous = row;
                continue;
            }
            parts.push(column_range(column, start, previous));
            start = row;
            previous = row;
        }
        parts.push(column_range(column, start, previous));
    }
    parts.sort();
    parts.join(" ")
}

fn sqref_of_ranges(ranges: &[Range]) -> String {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|range| {
        (
            range.start.row,
            range.start.col,
            range.end.row,
            range.end.col,
        )
    });
    sorted
        .iter()
        .map(|range| range.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

fn column_range(column: ColIdx, start: u32, end: u32) -> String {
    let Some(first) = RowIdx::new(start).map(|row| CellPos::new(row, column)) else {
        return String::new();
    };
    if start == end {
        return first.to_string();
    }
    let Some(last) = RowIdx::new(end).map(|row| CellPos::new(row, column)) else {
        return first.to_string();
    };
    format!("{first}:{last}")
}

pub fn parse_sqref(sqref: &str) -> Vec<Range> {
    sqref
        .split_ascii_whitespace()
        .filter_map(Range::parse_a1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    #[test]
    fn sqref_round_trips_through_ranges() {
        let cells = vec![pos("A1"), pos("A2"), pos("A3"), pos("C1")];
        assert_eq!(sqref_of(&cells), "A1:A3 C1");
        let ranges = parse_sqref(&sqref_of(&cells));
        let mut back: Vec<CellPos> = ranges.iter().flat_map(Range::positions).collect();
        back.sort_by_key(|cell| (cell.row.get(), cell.col.get()));
        assert_eq!(back, cells);
    }

    #[test]
    fn session_ignores_follow_the_sheet_id_on_undo_and_redo() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(7), 1, vec![pos("A1"), pos("B2")], false, 0);
        assert!(ignored.is_ignored(1, pos("A1")));
        assert!(!ignored.is_ignored(7, pos("A1")));
        assert!(!ignored.pop_undo(0).unwrap().persistent);
        assert!(!ignored.is_ignored(1, pos("A1")));
        assert!(!ignored.pop_redo(0).unwrap().persistent);
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(ignored.take_transient_step());
        assert!(!ignored.take_transient_step());
    }

    #[test]
    fn edits_clear_only_the_cells_they_cover() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, vec![pos("A1"), pos("B2")], true, 0);
        assert!(ignored.edited(1, Range::parse_a1("A1").unwrap()));
        assert!(!ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(!ignored.edited(1, Range::parse_a1("C3").unwrap()));
    }

    #[test]
    fn undo_and_redo_restore_the_sets() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, vec![pos("A1")], true, 0);
        ignored.add(SheetId(0), 1, vec![pos("B2")], false, 0);
        assert!(!ignored.pop_undo(0).unwrap().persistent);
        assert!(!ignored.is_ignored(1, pos("B2")));
        assert!(!ignored.pop_redo(0).unwrap().persistent);
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(ignored.take_transient_step());
        assert!(!ignored.take_transient_step());
    }

    #[test]
    fn a_model_step_newer_than_an_ignore_is_undone_first() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, vec![pos("A1")], true, 1);
        assert!(ignored.pop_undo(2).is_none());
        ignored.model_stepped(1);
        assert!(ignored.pop_undo(1).is_some());
        ignored.model_stepped(0);
        assert!(ignored.pop_redo(0).is_none());
        ignored.model_stepped(1);
        assert!(ignored.pop_redo(1).is_some());
        assert!(ignored.is_ignored(1, pos("A1")));
    }

    #[test]
    fn a_new_model_edit_empties_the_redo_side() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, vec![pos("A1")], true, 1);
        assert!(ignored.pop_undo(1).is_some());
        assert!(ignored.pop_redo(2).is_none());
        assert!(!ignored.is_ignored(1, pos("A1")));
    }

    #[test]
    fn inserted_and_deleted_lines_shift_the_sets() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, vec![pos("A3"), pos("B1")], true, 0);
        ignored.shift_lines(1, LineAxis::Row, 2, 1, true);
        assert!(ignored.is_ignored(1, pos("A4")));
        assert!(ignored.is_ignored(1, pos("B1")));
        ignored.shift_lines(1, LineAxis::Row, 1, 1, false);
        assert!(ignored.is_ignored(1, pos("A3")));
        assert!(!ignored.is_ignored(1, pos("B1")));
    }

    #[test]
    fn ranges_merge_and_edits_split_them() {
        let ignored = IgnoredNumbers::from_parts([(1, vec!["A1:A3 A2 B2".to_string()])]);
        assert!(ignored.is_ignored(1, pos("A2")));
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(!ignored.is_ignored(1, pos("B1")));
        assert_eq!(ignored.sqref_for(1), "A1:A3 B2");
        let mut split = ignored;
        assert!(split.edited(1, Range::parse_a1("A2").unwrap()));
        assert!(!split.is_ignored(1, pos("A2")));
        assert!(split.is_ignored(1, pos("A1")));
        assert!(split.is_ignored(1, pos("A3")));
        assert!(split.is_ignored(1, pos("B2")));
    }

    #[test]
    fn unparsable_tokens_are_carried_unchanged() {
        let ignored = IgnoredNumbers::from_parts([(1, vec!["A1 $A$2 A:A 1:1 nope".to_string()])]);
        assert!(ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("A2")));
        let sqref = ignored.sqref_for(1);
        for token in ["A1", "A2", "$A$2", "A:A", "1:1", "nope"] {
            assert!(sqref.split(' ').any(|held| held == token), "{sqref}");
        }
    }

    #[test]
    fn the_workbook_wide_cap_carries_the_rest_as_text() {
        let mut tokens = Vec::new();
        for index in 0..MAX_IGNORED_RANGES + 8 {
            tokens.push(format!("A{}", 2 * index + 1));
        }
        let ignored = IgnoredNumbers::from_parts([(1, vec![tokens.join(" ")])]);
        assert!(ignored.is_ignored(1, pos("A1")));
        assert!(!ignored.is_ignored(1, pos(&format!("A{}", 2 * (MAX_IGNORED_RANGES + 8) - 1))));
        let sqref = ignored.sqref_for(1);
        assert!(sqref.split(' ').any(|held| held == "A1"));
        assert!(
            sqref
                .split(' ')
                .any(|held| { held == format!("A{}", 2 * (MAX_IGNORED_RANGES + 8) - 1) })
        );
    }
}
