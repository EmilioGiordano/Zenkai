#![forbid(unsafe_code)]

use std::collections::{BTreeSet, HashMap, HashSet};

use zenkai_types::{CellPos, LineAxis, Range, SheetId};

const MAX_INITIAL_CELLS: u64 = 1_048_576;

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
    file: HashMap<u32, BTreeSet<(u32, u32)>>,
    session: HashSet<(u32, CellPos)>,
    undo: Vec<IgnoreOp>,
    redo: Vec<IgnoreOp>,
    transient_step: bool,
    model_depth: usize,
}

impl IgnoredNumbers {
    pub fn from_ranges(ranges: impl IntoIterator<Item = (u32, Vec<Range>)>) -> IgnoredNumbers {
        let mut ignored = IgnoredNumbers::default();
        for (id, list) in ranges {
            let mut cells = BTreeSet::new();
            let mut count = 0;
            for range in list {
                for pos in range.positions() {
                    if count >= MAX_INITIAL_CELLS {
                        tracing::warn!(
                            sheet = id,
                            "too many ignored errors to keep; the flags stay until ignored again"
                        );
                        break;
                    }
                    cells.insert((pos.row.get(), u32::from(pos.col.get())));
                    count += 1;
                }
            }
            if !cells.is_empty() {
                ignored.file.insert(id, cells);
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
            .is_some_and(|cells| cells.contains(&(pos.row.get(), u32::from(pos.col.get()))))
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
            for pos in &cells {
                entry.insert((pos.row.get(), u32::from(pos.col.get())));
            }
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

    pub fn edited(&mut self, id: u32, range: Range) {
        if let Some(cells) = self.file.get_mut(&id) {
            cells.retain(|(row, col)| {
                let Some(pos) = cell_at(*row, *col) else {
                    return false;
                };
                !range.contains(pos)
            });
        }
        self.session
            .retain(|(cell_id, pos)| *cell_id != id || !range.contains(*pos));
        // A cleared ignore leaves no stale undo behind: an undo past it would pop a
        // side step that changes nothing instead of the edit it should replay.
        for op in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if op.id == id {
                op.cells.retain(|pos| !range.contains(*pos));
            }
        }
        self.undo.retain(|op| !op.cells.is_empty());
        self.redo.retain(|op| !op.cells.is_empty());
    }

    pub fn clear_sheet(&mut self, id: u32) {
        self.file.remove(&id);
        self.session.retain(|(cell_id, _)| *cell_id != id);
    }

    pub fn prune(&mut self, id: u32, cells: &[CellPos]) {
        if cells.is_empty() {
            return;
        }
        if let Some(kept) = self.file.get_mut(&id) {
            for pos in cells {
                kept.remove(&(pos.row.get(), u32::from(pos.col.get())));
            }
        }
        for pos in cells {
            self.session.remove(&(id, *pos));
        }
    }

    pub fn shift_lines(&mut self, id: u32, axis: LineAxis, from: u32, count: u32, insert: bool) {
        let shift = |value: u32| -> Option<u32> {
            if insert {
                (value >= from).then(|| value + count)
            } else if value >= from && value < from + count {
                None
            } else if value >= from + count {
                Some(value - count)
            } else {
                Some(value)
            }
        };
        let shift_cell = |pos: CellPos| -> Option<CellPos> {
            let (row, col) = (pos.row.get(), u32::from(pos.col.get()));
            match axis {
                LineAxis::Row => shift(row).and_then(zenkai_types::RowIdx::new).map(|row| {
                    CellPos::new(row, pos.col)
                }),
                LineAxis::Column => shift(col)
                    .and_then(|col| zenkai_types::ColIdx::new(u16::try_from(col).ok()?))
                    .map(|col| CellPos::new(pos.row, col)),
            }
        };
        if let Some(cells) = self.file.get_mut(&id) {
            let moved: BTreeSet<(u32, u32)> = cells
                .iter()
                .filter_map(|(row, col)| cell_at(*row, *col))
                .filter_map(shift_cell)
                .map(|pos| (pos.row.get(), u32::from(pos.col.get())))
                .collect();
            *cells = moved;
        }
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

    pub fn file_cells(&self, id: u32) -> Vec<CellPos> {
        self.file
            .get(&id)
            .map(|cells| {
                cells
                    .iter()
                    .filter_map(|(row, col)| cell_at(*row, *col))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn remove(&mut self, op: &IgnoreOp) {
        if op.persistent {
            if let Some(cells) = self.file.get_mut(&op.id) {
                for pos in &op.cells {
                    cells.remove(&(pos.row.get(), u32::from(pos.col.get())));
                }
            }
        } else {
            for pos in &op.cells {
                self.session.remove(&(op.sheet, *pos));
            }
        }
    }

    fn apply(&mut self, op: &IgnoreOp) {
        if op.persistent {
            let entry = self.file.entry(op.id).or_default();
            for pos in &op.cells {
                entry.insert((pos.row.get(), u32::from(pos.col.get())));
            }
        } else {
            self.session
                .extend(op.cells.iter().map(|pos| (op.sheet, *pos)));
        }
    }
}

fn cell_at(row: u32, col: u32) -> Option<CellPos> {
    Some(CellPos::new(
        zenkai_types::RowIdx::new(row)?,
        zenkai_types::ColIdx::new(u16::try_from(col).ok()?)?,
    ))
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
        let Some(column) = zenkai_types::ColIdx::new(col) else {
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

fn column_range(
    column: zenkai_types::ColIdx,
    start: u32,
    end: u32,
) -> String {
    let Some(first) = zenkai_types::RowIdx::new(start)
        .map(|row| CellPos::new(row, column))
    else {
        return String::new();
    };
    if start == end {
        return first.to_string();
    }
    let Some(last) = zenkai_types::RowIdx::new(end).map(|row| CellPos::new(row, column)) else {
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
    fn edits_clear_only_the_cells_they_cover() {
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, vec![pos("A1"), pos("B2")], true, 0);
        ignored.edited(1, Range::parse_a1("A1").unwrap());
        assert!(!ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("B2")));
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
}
