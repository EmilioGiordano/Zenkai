#![forbid(unsafe_code)]

use std::collections::HashMap;

use zenkai_types::{CellPos, LineOp, Range, SheetId};

use crate::error::EngineError;
use crate::model::HistoryStep;
use crate::range_set::{RangeSet, shifted};

// Bounds what an open reads into ranges and what one ignore can add: a range and its index
// take 24 bytes, so 1.5 MB in all. Edits that split ranges may pass it.
const MAX_IGNORED_RANGES: usize = 65_536;

#[derive(Clone, Debug)]
pub struct IgnoreOp {
    pub sheet: SheetId,
    pub id: u32,
    pub ranges: RangeSet,
    pub persistent: bool,
    model_depth: usize,
}

#[derive(Clone, Debug, Default)]
struct SheetIgnores {
    file: RangeSet,
    // The sqref tokens kept as text: those that name no cells and those past the cap.
    carried: String,
    session: RangeSet,
}

impl SheetIgnores {
    fn set_mut(&mut self, persistent: bool) -> &mut RangeSet {
        match persistent {
            true => &mut self.file,
            false => &mut self.session,
        }
    }

    fn is_empty(&self) -> bool {
        self.file.is_empty() && self.carried.is_empty() && self.session.is_empty()
    }

    // Text that names no cells cannot be shifted, so it goes, as the other elements a move
    // leaves wrong do.
    fn shifted(&self, op: LineOp) -> SheetIgnores {
        let mut carried = String::new();
        for range in self
            .carried
            .split_ascii_whitespace()
            .filter_map(Range::parse_a1)
            .filter_map(|range| shifted(range, op))
        {
            push_token(&mut carried, &range.to_string());
        }
        SheetIgnores {
            file: self.file.shifted(op),
            carried,
            session: self.session.shifted(op),
        }
    }
}

// A row or column move on a sheet that held ignores. Every undo and redo of the move
// exchanges `other` with what the sheet holds. `model_depth` counts the move itself.
#[derive(Clone, Debug)]
struct LineMove {
    id: u32,
    other: SheetIgnores,
    model_depth: usize,
}

#[derive(Clone, Debug, Default)]
pub struct IgnoredNumbers {
    sheets: HashMap<u32, SheetIgnores>,
    undo: Vec<IgnoreOp>,
    redo: Vec<IgnoreOp>,
    moves: Vec<LineMove>,
    undone_moves: Vec<LineMove>,
    transient_step: bool,
    model_depth: usize,
}

impl IgnoredNumbers {
    pub fn from_parts(parts: impl IntoIterator<Item = (u32, Vec<String>)>) -> IgnoredNumbers {
        let mut ignored = IgnoredNumbers::default();
        let mut total = 0;
        for (id, sqrefs) in parts {
            let mut ranges = Vec::new();
            let mut carried = String::new();
            for token in sqrefs
                .iter()
                .flat_map(|sqref| sqref.split_ascii_whitespace())
            {
                match Range::parse_a1(token) {
                    Some(range) => ranges.push(range),
                    None => push_token(&mut carried, token),
                }
            }
            let mut file = RangeSet::of(ranges);
            let extra = file.split_off(MAX_IGNORED_RANGES - total);
            if !extra.is_empty() {
                tracing::warn!(
                    sheet = id,
                    kept = file.len(),
                    "too many ignored errors to keep; the rest stay until ignored again"
                );
            }
            for range in extra {
                push_token(&mut carried, &range.to_string());
            }
            total += file.len();
            ignored.sheets.insert(
                id,
                SheetIgnores {
                    file,
                    carried,
                    session: RangeSet::default(),
                },
            );
        }
        ignored
    }

    pub fn is_ignored(&self, id: u32, pos: CellPos) -> bool {
        self.sheets
            .get(&id)
            .is_some_and(|sheet| sheet.session.contains(pos) || sheet.file.contains(pos))
    }

    // Ignores live beside the model's history, so each remembers how many model steps
    // preceded it; undo and redo interleave the two by that depth. A model depth that
    // moved without an undo or redo here means a new edit, which empties the redo side.
    pub fn sync(&mut self, model_depth: usize) {
        if model_depth != self.model_depth {
            self.redo.clear();
            self.undone_moves.clear();
            self.model_depth = model_depth;
        }
    }

    // Refuses, changing nothing, what would hold more ranges than a reopen reads back.
    pub fn add(
        &mut self,
        sheet: SheetId,
        id: u32,
        cells: &[CellPos],
        persistent: bool,
        model_depth: usize,
    ) -> Result<(), EngineError> {
        if cells.is_empty() {
            return Ok(());
        }
        let ranges = RangeSet::of(cells.iter().copied().map(Range::single));
        let total: usize = self
            .sheets
            .values()
            .map(|sheet| sheet.file.len() + sheet.session.len())
            .sum();
        let held = self.sheets.entry(id).or_default().set_mut(persistent);
        let joined = held.joined(&ranges);
        if total - held.len() + joined.len() > MAX_IGNORED_RANGES {
            return Err(EngineError::TooManyIgnoredErrors);
        }
        *held = joined;
        self.sync(model_depth);
        self.redo.clear();
        self.undone_moves.clear();
        self.undo.push(IgnoreOp {
            sheet,
            id,
            ranges,
            persistent,
            model_depth,
        });
        self.transient_step = false;
        Ok(())
    }

    pub fn pop_undo(&mut self, model_depth: usize) -> Option<IgnoreOp> {
        self.sync(model_depth);
        if self.undo.last()?.model_depth < model_depth {
            return None;
        }
        let op = self.undo.pop()?;
        let sheet = self.sheets.entry(op.id).or_default();
        sheet.set_mut(op.persistent).subtract(&op.ranges);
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
        let sheet = self.sheets.entry(op.id).or_default();
        let held = sheet.set_mut(op.persistent);
        *held = held.joined(&op.ranges);
        self.undo.push(op.clone());
        self.transient_step = !op.persistent;
        Some(op)
    }

    // Whether the file's ignored errors changed.
    pub fn edited(&mut self, id: u32, cells: &RangeSet) -> bool {
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return false;
        };
        let changed = sheet.file.subtract(cells);
        sheet.session.subtract(cells);
        // A cleared ignore leaves no stale undo behind: an undo past it would pop a
        // side step that changes nothing instead of the edit it should replay. Ignores
        // older than the sheet's last move name cells where they were before it, and
        // undoing that move gives them back.
        let moved_at = self
            .moves
            .iter()
            .rfind(|moved| moved.id == id)
            .map_or(0, |moved| moved.model_depth);
        for op in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if op.id == id && op.model_depth >= moved_at {
                op.ranges.subtract(cells);
            }
        }
        self.undo.retain(|op| !op.ranges.is_empty());
        self.redo.retain(|op| !op.ranges.is_empty());
        changed
    }

    // Whether the sheet held ignores to move. Called once the model holds the move.
    pub fn lines_moved(&mut self, id: u32, op: LineOp, model_depth: usize) -> bool {
        self.sync(model_depth);
        let Some(sheet) = self.sheets.get_mut(&id).filter(|sheet| !sheet.is_empty()) else {
            return false;
        };
        let moved = sheet.shifted(op);
        self.moves.push(LineMove {
            id,
            other: std::mem::replace(sheet, moved),
            model_depth,
        });
        true
    }

    // The model replayed the move; `model_depth` is the depth after the replay.
    pub fn move_replayed(&mut self, step: HistoryStep, model_depth: usize) {
        let Some(mut replayed) = self.take_move(step, model_depth) else {
            return;
        };
        let sheet = self.sheets.entry(replayed.id).or_default();
        std::mem::swap(sheet, &mut replayed.other);
        match step {
            HistoryStep::Undo => self.undone_moves.push(replayed),
            HistoryStep::Redo => self.moves.push(replayed),
        }
    }

    pub fn move_replay_failed(&mut self, step: HistoryStep, model_depth: usize) {
        self.take_move(step, model_depth);
    }

    // `None` for a move of a sheet that held no ignores.
    fn take_move(&mut self, step: HistoryStep, model_depth: usize) -> Option<LineMove> {
        let (moves, counted) = match step {
            HistoryStep::Undo => (&mut self.moves, model_depth + 1),
            HistoryStep::Redo => (&mut self.undone_moves, model_depth),
        };
        moves.pop_if(|moved| moved.model_depth == counted)
    }

    pub fn clear_sheet(&mut self, id: u32) {
        self.sheets.remove(&id);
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
        let mut sqref = String::new();
        if let Some(sheet) = self.sheets.get(&id) {
            for range in sheet.file.iter() {
                push_token(&mut sqref, &range.to_string());
            }
            if !sheet.carried.is_empty() {
                push_token(&mut sqref, &sheet.carried);
            }
        }
        sqref
    }
}

fn push_token(sqref: &mut String, token: &str) {
    if !sqref.is_empty() {
        sqref.push(' ');
    }
    sqref.push_str(token);
}

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange};

    use super::*;

    fn pos(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn cells(text: &str) -> RangeSet {
        RangeSet::of(Range::parse_a1(text))
    }

    fn ignore(
        ignored: &mut IgnoredNumbers,
        sheet: SheetId,
        id: u32,
        cells: &[&str],
        persistent: bool,
        model_depth: usize,
    ) {
        let cells: Vec<CellPos> = cells.iter().map(|cell| pos(cell)).collect();
        ignored
            .add(sheet, id, &cells, persistent, model_depth)
            .unwrap();
    }

    #[test]
    fn sqref_round_trips_through_ranges() {
        let ignored = IgnoredNumbers::from_parts([(1, vec!["C1 A1:A3".to_string()])]);
        let sqref = ignored.sqref_for(1);
        assert_eq!(sqref, "A1:A3 C1");
        let again = IgnoredNumbers::from_parts([(1, vec![sqref.clone()])]);
        assert_eq!(again.sqref_for(1), sqref);
        for cell in ["A1", "A2", "A3", "C1"] {
            assert!(again.is_ignored(1, pos(cell)));
        }
        assert!(!again.is_ignored(1, pos("B1")));
    }

    #[test]
    fn session_ignores_follow_the_sheet_id_on_undo_and_redo() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(7), 1, &["A1", "B2"], false, 0);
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
        ignore(&mut ignored, SheetId(0), 1, &["A1", "B2"], true, 0);
        assert!(ignored.edited(1, &cells("A1")));
        assert!(!ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(!ignored.edited(1, &cells("C3")));
    }

    #[test]
    fn undo_and_redo_restore_the_sets() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A1"], true, 0);
        ignore(&mut ignored, SheetId(0), 1, &["B2"], false, 0);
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
        ignore(&mut ignored, SheetId(0), 1, &["A1"], true, 1);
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
        ignore(&mut ignored, SheetId(0), 1, &["A1"], true, 1);
        assert!(ignored.pop_undo(1).is_some());
        assert!(ignored.pop_redo(2).is_none());
        assert!(!ignored.is_ignored(1, pos("A1")));
    }

    fn insert_row(at: u32) -> LineOp {
        LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at,
            count: 1,
        }
    }

    #[test]
    fn a_move_shifts_every_ignore_and_its_undo_and_redo_exchange_them() {
        let mut ignored = IgnoredNumbers::from_parts([(1, vec!["A3 B1:B4 A:A".to_string()])]);
        ignore(&mut ignored, SheetId(0), 1, &["C3"], false, 0);
        assert!(ignored.lines_moved(1, insert_row(1), 1));
        assert_eq!(ignored.sqref_for(1), "B1:B5 A4");
        assert!(ignored.is_ignored(1, pos("C4")));
        assert!(!ignored.is_ignored(1, pos("C3")));
        ignored.model_stepped(0);
        ignored.move_replayed(HistoryStep::Undo, 0);
        assert_eq!(ignored.sqref_for(1), "B1:B4 A3 A:A");
        assert!(ignored.is_ignored(1, pos("C3")));
        ignored.model_stepped(1);
        ignored.move_replayed(HistoryStep::Redo, 1);
        assert_eq!(ignored.sqref_for(1), "B1:B5 A4");
        assert!(ignored.is_ignored(1, pos("C4")));
        assert!(!ignored.lines_moved(2, insert_row(1), 2));
    }

    #[test]
    fn an_edit_after_a_move_leaves_the_older_ignore_to_undo() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A3"], true, 0);
        assert!(ignored.lines_moved(1, insert_row(0), 1));
        assert!(!ignored.edited(1, &cells("A3")));
        assert!(ignored.is_ignored(1, pos("A4")));
        assert!(ignored.pop_undo(2).is_none());
        ignored.model_stepped(1);
        assert!(ignored.pop_undo(1).is_none());
        ignored.model_stepped(0);
        ignored.move_replayed(HistoryStep::Undo, 0);
        assert!(ignored.is_ignored(1, pos("A3")));
        assert!(ignored.pop_undo(0).is_some());
        assert_eq!(ignored.sqref_for(1), "");
    }

    #[test]
    fn a_failed_replay_restores_nothing_later() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A3"], true, 0);
        assert!(ignored.lines_moved(1, insert_row(0), 1));
        ignored.move_replay_failed(HistoryStep::Undo, 0);
        ignored.move_replayed(HistoryStep::Redo, 1);
        assert!(ignored.is_ignored(1, pos("A4")));
    }

    #[test]
    fn ranges_merge_and_edits_split_them() {
        let ignored = IgnoredNumbers::from_parts([(1, vec!["A1:A3 A2 B2".to_string()])]);
        assert!(ignored.is_ignored(1, pos("A2")));
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(!ignored.is_ignored(1, pos("B1")));
        assert_eq!(ignored.sqref_for(1), "A1:A3 B2");
        let mut split = ignored;
        assert!(split.edited(1, &cells("A2")));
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
        assert_eq!(sqref, "A1:A2 A:A 1:1 nope");
    }

    #[test]
    fn an_edit_forgets_an_absolute_reference() {
        let mut ignored = IgnoredNumbers::from_parts([(1, vec!["$A$2 $B$1:$B$3".to_string()])]);
        assert!(ignored.is_ignored(1, pos("A2")));
        assert!(ignored.edited(1, &cells("A2")));
        assert!(ignored.edited(1, &cells("B2")));
        assert_eq!(ignored.sqref_for(1), "B1 B3");
    }

    #[test]
    fn an_ignore_past_the_cap_is_refused_and_changes_nothing() {
        let alternating: Vec<CellPos> = (0..MAX_IGNORED_RANGES)
            .map(|index| pos(&format!("A{}", 2 * index + 1)))
            .collect();
        let mut ignored = IgnoredNumbers::default();
        ignored.add(SheetId(0), 1, &alternating, true, 0).unwrap();
        let before = ignored.sqref_for(1);
        for (id, persistent) in [(1, true), (1, false), (2, true)] {
            assert!(matches!(
                ignored.add(SheetId(0), id, &[pos("C1")], persistent, 0),
                Err(EngineError::TooManyIgnoredErrors)
            ));
            assert!(!ignored.is_ignored(id, pos("C1")));
        }
        assert_eq!(ignored.sqref_for(1), before);
        ignored.add(SheetId(0), 1, &[pos("A2")], true, 0).unwrap();
        assert!(ignored.is_ignored(1, pos("A2")));
        assert!(ignored.pop_undo(0).is_some());
        assert_eq!(ignored.sqref_for(1), before);
        assert!(ignored.pop_undo(0).is_some());
        assert_eq!(ignored.sqref_for(1), "");
        assert!(ignored.pop_redo(0).is_some());
        assert_eq!(ignored.sqref_for(1), before);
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
