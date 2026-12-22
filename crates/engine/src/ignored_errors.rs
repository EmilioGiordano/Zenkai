#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};

use zenkai_types::{CellPos, ColIdx, LineOp, Range, RowIdx, SheetId};

use crate::carried_moves::drop_before;
use crate::error::EngineError;
use crate::kept_beside::Weight;
use crate::model::HistoryStep;
use crate::range_set::{MoveLeft, RangeSet, cut_out, reversed, shifted};

// Bounds what an open reads into ranges and what one ignore can add: a range and its index
// take 32 bytes, so 2 MB in all. Edits that split ranges may pass it.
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
    // The sqref tokens kept as text: those that cannot be read and those past the cap.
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

    fn weigh(&self, weight: &mut Weight) {
        self.file.weigh(weight);
        weight.string(&self.carried);
        self.session.weigh(weight);
    }

    fn is_empty(&self) -> bool {
        self.file.is_empty() && self.carried.is_empty() && self.session.is_empty()
    }

    // `left` is what the opposite move left out; returns what this one does.
    fn move_lines(&mut self, op: LineOp, left: &LeftOut) -> LeftOut {
        let (carried, left_out) = moved_tokens(&self.carried, op);
        self.carried = carried;
        if !left.carried.is_empty() {
            push_token(&mut self.carried, &left.carried);
        }
        LeftOut {
            file: self.file.move_lines(op, &left.file),
            carried: left_out,
            session: self.session.move_lines(op, &left.session),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct LeftOut {
    file: MoveLeft,
    carried: String,
    session: MoveLeft,
}

// The tokens after the move and what moving them back does not bring. Text that names no
// cells cannot be shifted, so it goes, as the other elements a move leaves wrong do.
fn moved_tokens(tokens: &str, op: LineOp) -> (String, String) {
    let (mut moved, mut left_out) = (String::new(), String::new());
    for token in tokens.split_ascii_whitespace() {
        let Some(range) = Range::parse_a1(token) else {
            push_token(&mut left_out, token);
            continue;
        };
        let mut lost = vec![range];
        if let Some(after) = shifted(range, op) {
            push_token(&mut moved, &after.to_string());
            if let Some(back) = shifted(after, reversed(op)) {
                lost.clear();
                cut_out(range, back, &mut lost);
            }
        }
        for range in lost {
            push_token(&mut left_out, &range.to_string());
        }
    }
    (moved, left_out)
}

// What a step of the model did to a sheet's ignores: forgot those of the cells it wrote, or
// moved them with their rows or columns, or deleted the sheet with those it held.
#[derive(Clone, Debug)]
enum Done {
    Forgot { file: RangeSet, session: RangeSet },
    Moved { op: LineOp, left: LeftOut },
    Deleted(SheetIgnores),
}

// `from` is the model's depth before the step, so undoing down to it undoes this too.
#[derive(Clone, Debug)]
struct Change {
    id: u32,
    from: usize,
    done: Done,
}

impl Change {
    fn weigh(&self, weight: &mut Weight) {
        match &self.done {
            Done::Forgot { file, session } => {
                file.weigh(weight);
                session.weigh(weight);
            }
            Done::Moved { op: _, left } => {
                left.file.weigh(weight);
                weight.string(&left.carried);
                left.session.weigh(weight);
            }
            Done::Deleted(held) => held.weigh(weight),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct IgnoredNumbers {
    sheets: HashMap<u32, SheetIgnores>,
    undo: Vec<IgnoreOp>,
    redo: Vec<IgnoreOp>,
    done: Vec<Change>,
    undone: Vec<Change>,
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
                match Range::parse_a1(token).or_else(|| whole_lines(token)) {
                    Some(range) => ranges.push(range),
                    None => push_token(&mut carried, token),
                }
            }
            let (file, extra) = RangeSet::disjoint(ranges, MAX_IGNORED_RANGES - total);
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
            self.undone.clear();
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
        self.undone.clear();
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
        sheet.set_mut(op.persistent).take(&op.ranges);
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

    pub fn can_undo(&self, model_depth: usize) -> bool {
        self.undo
            .last()
            .is_some_and(|op| op.model_depth >= model_depth)
    }

    // A depth that moved without an undo or redo means the redo side is stale, as in `sync`.
    pub fn can_redo(&self, model_depth: usize) -> bool {
        self.model_depth == model_depth
            && self
                .redo
                .last()
                .is_some_and(|op| op.model_depth <= model_depth)
    }

    // Whether the sheet holds an ignore that writing a cell could forget.
    pub fn holds_any(&self, id: u32) -> bool {
        self.sheets
            .get(&id)
            .is_some_and(|sheet| !sheet.file.is_empty() || !sheet.session.is_empty())
    }

    // Forgets the ignores of `cells`, about to be written by the step after `model_depth`.
    // Whether the file's ignored errors changed.
    pub fn forget(&mut self, id: u32, cells: &RangeSet, model_depth: usize) -> bool {
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return false;
        };
        let (file, session) = (sheet.file.take(cells), sheet.session.take(cells));
        let changed = !file.is_empty();
        self.push_forgotten(id, model_depth, file, session);
        changed
    }

    pub fn changes(&self) -> usize {
        self.done.len()
    }

    // Gives back the ignores of `cells` forgotten since there were `since` changes.
    pub fn give_back(&mut self, id: u32, cells: &RangeSet, since: usize) -> bool {
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return false;
        };
        let mut changed = false;
        for change in self.done.iter_mut().skip(since) {
            if change.id == id
                && let Done::Forgot { file, session } = &mut change.done
            {
                let back = file.take(cells);
                changed |= !back.is_empty();
                sheet.file = sheet.file.joined(&back);
                sheet.session = sheet.session.joined(&session.take(cells));
            }
        }
        changed
    }

    // As `forget`, for cells each written by its own step.
    pub fn forget_each(&mut self, id: u32, cells: &[CellPos], model_depth: usize) -> bool {
        let Some(sheet) = self.sheets.get_mut(&id) else {
            return false;
        };
        let all = RangeSet::of(cells.iter().copied().map(Range::single));
        let (file, session) = (sheet.file.take(&all), sheet.session.take(&all));
        if file.is_empty() && session.is_empty() {
            return false;
        }
        let mut seen = HashSet::new();
        for (index, pos) in cells.iter().enumerate() {
            if !seen.insert(*pos) {
                continue;
            }
            let held =
                |set: &RangeSet| RangeSet::of(set.contains(*pos).then(|| Range::single(*pos)));
            self.push_forgotten(id, model_depth + index, held(&file), held(&session));
        }
        !file.is_empty()
    }

    fn push_forgotten(&mut self, id: u32, from: usize, file: RangeSet, session: RangeSet) {
        if !file.is_empty() || !session.is_empty() {
            self.done.push(Change {
                id,
                from,
                done: Done::Forgot { file, session },
            });
        }
    }

    // Whether the sheet held ignores to move. Called once the model holds the move.
    pub fn lines_moved(&mut self, id: u32, op: LineOp, model_depth: usize) -> bool {
        self.sync(model_depth);
        let Some(sheet) = self.sheets.get_mut(&id).filter(|sheet| !sheet.is_empty()) else {
            return false;
        };
        let left = sheet.move_lines(op, &LeftOut::default());
        self.done.push(Change {
            id,
            from: model_depth.saturating_sub(1),
            done: Done::Moved { op, left },
        });
        true
    }

    // The model replayed a step; `model_depth` is its depth after it. Returns the sheets
    // whose file ignores are to be written again.
    pub fn replayed(&mut self, step: HistoryStep, model_depth: usize) -> Vec<u32> {
        let mut rewritten = Vec::new();
        while let Some(mut change) = self.next_change(step, model_depth) {
            rewritten.extend(self.exchange(&mut change, step));
            match step {
                HistoryStep::Undo => self.undone.push(change),
                HistoryStep::Redo => self.done.push(change),
            }
        }
        rewritten.dedup();
        rewritten
    }

    pub fn replay_failed(&mut self, step: HistoryStep, model_depth: usize) {
        while self.next_change(step, model_depth).is_some() {}
    }

    // Gives back what was forgotten for a write that never became a step of the model.
    // Called with no edit group open, when the depth says which those are.
    pub fn settle(&mut self, model_depth: usize) -> Vec<u32> {
        let mut rewritten = Vec::new();
        while let Some(mut change) = self.next_change(HistoryStep::Undo, model_depth) {
            rewritten.extend(self.exchange(&mut change, HistoryStep::Undo));
        }
        rewritten.dedup();
        rewritten
    }

    // What the step after the depth `from` left here, for its undo or for its redo.
    pub(crate) fn weigh_step(&self, step: HistoryStep, from: usize, weight: &mut Weight) {
        let changes = match step {
            HistoryStep::Undo => &self.done,
            HistoryStep::Redo => &self.undone,
        };
        let own = changes
            .iter()
            .rev()
            .take_while(|change| change.from == from);
        own.for_each(|change| change.weigh(weight));
    }

    // Whether an ignore or a change belongs to a step below `bottom`, which the model dropped.
    pub fn holds_steps_before(&self, bottom: usize) -> bool {
        self.undo.first().is_some_and(|op| op.model_depth < bottom)
            || self.done.first().is_some_and(|change| change.from < bottom)
    }

    pub fn drop_before(&mut self, bottom: usize) {
        drop_before(&mut self.undo, bottom, |op| op.model_depth);
        drop_before(&mut self.done, bottom, |change| change.from);
    }

    fn next_change(&mut self, step: HistoryStep, model_depth: usize) -> Option<Change> {
        match step {
            HistoryStep::Undo => self.done.pop_if(|change| change.from >= model_depth),
            HistoryStep::Redo => self.undone.pop_if(|change| change.from < model_depth),
        }
    }

    fn exchange(&mut self, change: &mut Change, step: HistoryStep) -> Option<u32> {
        let sheet = self.sheets.entry(change.id).or_default();
        match &mut change.done {
            Done::Moved { op, left } => {
                let op = match step {
                    HistoryStep::Undo => reversed(*op),
                    HistoryStep::Redo => *op,
                };
                *left = sheet.move_lines(op, left);
                Some(change.id)
            }
            Done::Deleted(held) => {
                std::mem::swap(sheet, held);
                Some(change.id)
            }
            Done::Forgot { file, session } => {
                match step {
                    HistoryStep::Undo => {
                        sheet.file = sheet.file.joined(file);
                        sheet.session = sheet.session.joined(session);
                    }
                    HistoryStep::Redo => {
                        sheet.file.take(file);
                        sheet.session.take(session);
                    }
                }
                (!file.is_empty()).then_some(change.id)
            }
        }
    }

    // The step after `model_depth` deletes the sheet, whose id the next sheet added may take.
    // Whether it held ignores.
    pub fn delete_sheet(&mut self, id: u32, model_depth: usize) -> bool {
        let Some(held) = self.sheets.remove(&id).filter(|sheet| !sheet.is_empty()) else {
            return false;
        };
        self.done.push(Change {
            id,
            from: model_depth,
            done: Done::Deleted(held),
        });
        true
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

// `A:C` or `1:3`, written back as the cells they are.
fn whole_lines(token: &str) -> Option<Range> {
    let (first, last) = token.split_once(':')?;
    let name = |side: &str| side.strip_prefix('$').unwrap_or(side).to_string();
    let (first, last) = (name(first), name(last));
    let both = |is: fn(&u8) -> bool| first.bytes().chain(last.bytes()).all(|byte| is(&byte));
    if both(u8::is_ascii_alphabetic) {
        Range::parse_a1(&format!("{first}1:{last}{}", RowIdx::LAST))
    } else if both(u8::is_ascii_digit) {
        Range::parse_a1(&format!("A{first}:{}{last}", ColIdx::LAST))
    } else {
        None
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
        assert!(ignored.forget(1, &cells("A1"), 0));
        assert!(!ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("B2")));
        assert!(!ignored.forget(1, &cells("C3"), 0));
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
        let mut ignored = IgnoredNumbers::from_parts([(1, vec!["A3 B1:B4 nope".to_string()])]);
        ignore(&mut ignored, SheetId(0), 1, &["C3"], false, 0);
        assert!(ignored.lines_moved(1, insert_row(1), 1));
        assert_eq!(ignored.sqref_for(1), "B1:B5 A4");
        assert!(ignored.is_ignored(1, pos("C4")));
        assert!(!ignored.is_ignored(1, pos("C3")));
        ignored.model_stepped(0);
        ignored.replayed(HistoryStep::Undo, 0);
        assert_eq!(ignored.sqref_for(1), "B1:B4 A3 nope");
        assert!(ignored.is_ignored(1, pos("C3")));
        ignored.model_stepped(1);
        ignored.replayed(HistoryStep::Redo, 1);
        assert_eq!(ignored.sqref_for(1), "B1:B5 A4");
        assert!(ignored.is_ignored(1, pos("C4")));
        assert!(!ignored.lines_moved(2, insert_row(1), 2));
    }

    #[test]
    fn moves_keep_only_what_they_remove() {
        let mut tokens: Vec<String> = (0..MAX_IGNORED_RANGES)
            .map(|index| format!("A{}", 2 * index + 20))
            .collect();
        tokens.extend(["C5".to_string(), "C9:C20".to_string()]);
        let mut ignored = IgnoredNumbers::default();
        ignored.sheets.insert(
            1,
            SheetIgnores {
                carried: tokens.join(" "),
                ..SheetIgnores::default()
            },
        );
        let before = ignored.sqref_for(1);
        let delete = LineOp {
            change: LineChange::Delete,
            ..insert_row(4)
        };
        for depth in 1..=8 {
            assert!(ignored.lines_moved(1, insert_row(4), depth));
        }
        let shifted = ignored.sqref_for(1);
        assert!(ignored.lines_moved(1, LineOp { at: 12, ..delete }, 9));
        let kept: Vec<&str> = ignored
            .done
            .iter()
            .filter_map(|change| match &change.done {
                Done::Moved { left, .. } => Some(left.carried.as_str()),
                Done::Forgot { .. } | Done::Deleted(_) => None,
            })
            .collect();
        assert_eq!(kept, ["", "", "", "", "", "", "", "", "C13"]);
        ignored.model_stepped(8);
        ignored.replayed(HistoryStep::Undo, 8);
        let sorted = |sqref: &str| {
            let mut tokens: Vec<String> = sqref.split(' ').map(str::to_string).collect();
            tokens.sort_unstable();
            tokens
        };
        assert_eq!(sorted(&ignored.sqref_for(1)), sorted(&shifted));
        ignored.model_stepped(0);
        ignored.replayed(HistoryStep::Undo, 0);
        assert_eq!(sorted(&ignored.sqref_for(1)), sorted(&before));
        ignored.model_stepped(9);
        ignored.replayed(HistoryStep::Redo, 9);
        ignored.model_stepped(0);
        ignored.replayed(HistoryStep::Undo, 0);
        assert_eq!(sorted(&ignored.sqref_for(1)), sorted(&before));
    }

    #[test]
    fn an_edit_after_a_move_leaves_the_older_ignore_to_undo() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A3"], true, 0);
        assert!(ignored.lines_moved(1, insert_row(0), 1));
        assert!(!ignored.forget(1, &cells("A3"), 1));
        assert!(ignored.is_ignored(1, pos("A4")));
        assert!(ignored.pop_undo(2).is_none());
        ignored.model_stepped(1);
        assert!(ignored.pop_undo(1).is_none());
        ignored.model_stepped(0);
        ignored.replayed(HistoryStep::Undo, 0);
        assert!(ignored.is_ignored(1, pos("A3")));
        assert!(ignored.pop_undo(0).is_some());
        assert_eq!(ignored.sqref_for(1), "");
    }

    #[test]
    fn forgotten_ignores_come_back_with_the_step_that_wrote_their_cells() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A1", "A2", "B1"], true, 0);
        ignore(&mut ignored, SheetId(0), 1, &["C1"], false, 0);
        let written = [pos("A1"), pos("D1"), pos("C1"), pos("A1")];
        assert!(ignored.forget_each(1, &written, 0));
        assert!(ignored.forget(1, &cells("B1"), 4));
        assert_eq!(ignored.sqref_for(1), "A2");
        ignored.model_stepped(4);
        assert_eq!(ignored.replayed(HistoryStep::Undo, 4), [1]);
        assert_eq!(ignored.sqref_for(1), "B1 A2");
        assert!(ignored.replayed(HistoryStep::Undo, 3).is_empty());
        assert!(!ignored.is_ignored(1, pos("C1")));
        assert!(ignored.replayed(HistoryStep::Undo, 2).is_empty());
        assert!(ignored.is_ignored(1, pos("C1")));
        ignored.replayed(HistoryStep::Undo, 1);
        assert!(!ignored.is_ignored(1, pos("A1")));
        ignored.replayed(HistoryStep::Undo, 0);
        assert!(ignored.is_ignored(1, pos("A1")));
        ignored.model_stepped(0);
        ignored.replayed(HistoryStep::Redo, 1);
        assert!(!ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("C1")));
    }

    #[test]
    fn what_was_forgotten_for_a_write_that_never_happened_comes_back() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A1", "B1"], true, 0);
        assert!(ignored.forget_each(1, &[pos("A1"), pos("B1")], 0));
        assert_eq!(ignored.settle(1), [1]);
        assert_eq!(ignored.sqref_for(1), "B1");
        assert!(ignored.settle(1).is_empty());
    }

    #[test]
    fn a_failed_replay_restores_nothing_later() {
        let mut ignored = IgnoredNumbers::default();
        ignore(&mut ignored, SheetId(0), 1, &["A3"], true, 0);
        assert!(ignored.lines_moved(1, insert_row(0), 1));
        ignored.replay_failed(HistoryStep::Undo, 0);
        ignored.replayed(HistoryStep::Redo, 1);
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
        assert!(split.forget(1, &cells("A2"), 0));
        assert!(!split.is_ignored(1, pos("A2")));
        assert!(split.is_ignored(1, pos("A1")));
        assert!(split.is_ignored(1, pos("A3")));
        assert!(split.is_ignored(1, pos("B2")));
    }

    #[test]
    fn unparsable_tokens_are_carried_unchanged() {
        let ignored =
            IgnoredNumbers::from_parts([(1, vec!["A1 $A$2 A: :1 A:1 ZZZ:A nope".to_string()])]);
        assert!(ignored.is_ignored(1, pos("A1")));
        assert!(ignored.is_ignored(1, pos("A2")));
        let sqref = ignored.sqref_for(1);
        assert_eq!(sqref, "A1:A2 A: :1 A:1 ZZZ:A nope");
    }

    #[test]
    fn whole_columns_and_rows_are_ignored_and_stay_whole_through_moves() {
        let mut ignored = IgnoredNumbers::from_parts([(1, vec!["$C:B 5:$4".to_string()])]);
        for cell in ["B1", "C1048576", "A4", "XFD5"] {
            assert!(ignored.is_ignored(1, pos(cell)), "{cell}");
        }
        for cell in ["A1", "D3", "A6"] {
            assert!(!ignored.is_ignored(1, pos(cell)), "{cell}");
        }
        assert!(ignored.lines_moved(1, insert_row(0), 1));
        assert!(ignored.is_ignored(1, pos("B1")));
        assert!(ignored.is_ignored(1, pos("B1048576")));
        assert!(ignored.is_ignored(1, pos("A6")));
        assert!(!ignored.is_ignored(1, pos("A4")));
        ignored.model_stepped(0);
        ignored.replayed(HistoryStep::Undo, 0);
        assert!(ignored.is_ignored(1, pos("C1")));
        assert!(ignored.is_ignored(1, pos("A4")));
        assert!(!ignored.is_ignored(1, pos("A6")));
        assert!(ignored.forget(1, &cells("B2"), 0));
        assert!(!ignored.is_ignored(1, pos("B2")));
        assert!(ignored.is_ignored(1, pos("B3")));
    }

    #[test]
    fn an_edit_forgets_an_absolute_reference() {
        let mut ignored = IgnoredNumbers::from_parts([(1, vec!["$A$2 $B$1:$B$3".to_string()])]);
        assert!(ignored.is_ignored(1, pos("A2")));
        assert!(ignored.forget(1, &cells("A2"), 0));
        assert!(ignored.forget(1, &cells("B2"), 0));
        assert_eq!(ignored.sqref_for(1), "B1 B3");
    }

    #[test]
    fn overlapping_references_are_forgotten_cell_by_cell() {
        let mut ignored = IgnoredNumbers::from_parts([(1, vec!["A1:C3 B2:D4".to_string()])]);
        assert!(ignored.forget(1, &cells("C3"), 0));
        assert!(!ignored.is_ignored(1, pos("C3")));
        assert_eq!(ignored.sqref_for(1), "A1:C2 D2:D4 A3:B3 B4:C4");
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
