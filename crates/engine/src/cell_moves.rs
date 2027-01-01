// What moved cells, sheets or references, and what the user wrote over, logged so that something
// kept about a cell outside the model can follow it. The writes of an agent are not here: the
// reader compares the contents of the cells.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ironcalc::base::MovedLines;
use zenkai_types::{CellPos, LineAxis, LineChange, LineOp, Range, SheetId};

use crate::cell_entry::CellEntry;
use crate::model::HistoryStep;
use crate::range_set::{RangeSet, reversed, shifted};
use crate::table_formula::{RowAnchor, shift_formula};
use crate::workbook::{SheetSnapshot, Workbook};

// In the whole log: as many separate runs of visible rows as a filter can leave in a sheet of
// 1,048,576 rows. Kept twice at 16 bytes each, they are 16 MB.
pub(crate) const MAX_LOGGED_AREAS: usize = 524_288;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CellMove {
    Lines(LineOp),
    // Cells of the range changed places with others: a sort, a cut or duplicates removed.
    Mixed(Range),
    // The user wrote these cells.
    Overwritten(Arc<RangeSet>),
    // A sheet added next may take its key.
    SheetDeleted,
    // A sheet has another name or is gone.
    SheetNames,
    // The references to the cells of a cut follow them.
    Cut,
    // Taken back to this undo depth.
    Undone(usize),
    // A step that failed part way, or whose moves are not known.
    Unknown,
}

impl CellMove {
    fn carry(&self, pos: CellPos) -> Result<CellPos, Unfollowed> {
        match self {
            CellMove::Lines(op) => shifted(Range::single(pos), *op)
                .map(|range| range.start)
                .ok_or(Unfollowed::Gone),
            CellMove::Mixed(range) if range.contains(pos) => Err(Unfollowed::Lost),
            _ => Ok(pos),
        }
    }
}

// `sheet` is the `sheet_key` of the sheet of a move that is about one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoggedMove {
    sheet: Option<u32>,
    what: CellMove,
}

impl LoggedMove {
    pub(crate) fn areas(&self) -> usize {
        match &self.what {
            CellMove::Overwritten(cells) => cells.len(),
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfollowed {
    // Deleted, written by the user, or the write that left it was undone.
    Gone,
    // Still in the workbook, but where, or what its formula would read now, is not known.
    Lost,
}

// What the formula of each spill became, by its sheet and text, as many cells ask for it.
type FollowedFormulas = HashMap<(u32, Arc<str>), Option<Arc<str>>>;

// The moves since a cell was read, for its place and for what it held.
pub struct Follower {
    moves: Vec<LoggedMove>,
    names: Vec<(u32, String)>,
    all_names: Vec<String>,
    spills: RefCell<FollowedFormulas>,
}

impl Follower {
    // Whether every cell not overwritten is where it was and reads the same cells.
    pub fn is_still(&self) -> bool {
        self.moves
            .iter()
            .all(|moved| matches!(moved.what, CellMove::Overwritten(_)))
    }

    // Whether cells written in a sheet by the step that left the undo depth at `depth` can still
    // be followed.
    pub fn follows(&self, sheet: u32, depth: usize) -> Result<(), Unfollowed> {
        self.moves.iter().try_for_each(|moved| match &moved.what {
            CellMove::SheetDeleted if moved.sheet == Some(sheet) => Err(Unfollowed::Gone),
            CellMove::Undone(to) if *to < depth => Err(Unfollowed::Gone),
            CellMove::Unknown => Err(Unfollowed::Lost),
            _ => Ok(()),
        })
    }

    pub fn place(&self, sheet: u32, pos: CellPos) -> Result<CellPos, Unfollowed> {
        self.moves_in(sheet)
            .try_fold(pos, |pos, moved| match moved {
                CellMove::Overwritten(cells) if cells.contains(pos) => Err(Unfollowed::Gone),
                _ => moved.carry(pos),
            })
    }

    // The place of what goes with a cell and not with its value, such as a note.
    pub fn cell(&self, sheet: u32, pos: CellPos) -> Result<CellPos, Unfollowed> {
        self.moves_in(sheet)
            .try_fold(pos, |pos, moved| moved.carry(pos))
    }

    fn moves_in(&self, sheet: u32) -> impl Iterator<Item = &CellMove> {
        self.moves
            .iter()
            .filter(move |moved| moved.sheet == Some(sheet))
            .map(|moved| &moved.what)
    }

    // The entry of a cell of `sheet` with its formula reading the same cells as before the moves.
    // Lost when they cannot be told, or when moving the lines back would not give it again.
    pub fn entry(
        &self,
        sheet: u32,
        pos: CellPos,
        entry: &CellEntry,
    ) -> Result<CellEntry, Unfollowed> {
        let shared = entry.shared_array(pos).is_some();
        let rewrites = |moved: &LoggedMove| {
            matches!(
                moved.what,
                CellMove::Lines(_) | CellMove::Cut | CellMove::SheetNames
            )
        };
        // Only the first cell of the array has its formula, and all of them come back or none.
        if shared && self.moves.iter().any(rewrites) {
            return Err(Unfollowed::Lost);
        }
        let Some(formula) = entry.formula() else {
            return Ok(entry.clone());
        };
        let formula = self.formula(sheet, formula).ok_or(Unfollowed::Lost)?;
        Ok(entry.clone().with_formula(formula))
    }

    // The entry a write left. Unlike one to put back, it needs what spills over the cell, which
    // tells whether the cell is still as written.
    pub fn written(
        &self,
        sheet: u32,
        pos: CellPos,
        entry: &CellEntry,
    ) -> Result<CellEntry, Unfollowed> {
        let followed = self.entry(sheet, pos, entry)?;
        let Some((anchor, formula)) = entry.spill() else {
            return Ok(followed);
        };
        // Over the formula the user may have entered the same one.
        let anchor = self
            .moves_in(sheet)
            .try_fold(anchor, |pos, moved| moved.carry(pos))
            .map_err(|_| Unfollowed::Lost)?;
        let formula = self
            .spills
            .borrow_mut()
            .entry((sheet, Arc::clone(formula)))
            .or_insert_with(|| self.formula(sheet, formula).map(Arc::from))
            .clone()
            .ok_or(Unfollowed::Lost)?;
        Ok(followed.with_spill(anchor, formula))
    }

    fn formula(&self, sheet: u32, formula: &str) -> Option<String> {
        self.moves
            .iter()
            .try_fold(formula.to_string(), |formula, moved| match &moved.what {
                CellMove::Lines(op) => {
                    let shift = |text: &str, op: LineOp| {
                        let (own, edited) = (self.name(sheet), self.name(moved.sheet?));
                        shift_formula(text, op, own, edited, &self.all_names, RowAnchor::Normal)
                    };
                    let after = shift(&formula, *op)?;
                    (shift(&after, reversed(*op))? == formula).then_some(after)
                }
                CellMove::SheetNames if formula.contains('!') => None,
                CellMove::Cut => None,
                _ => Some(formula),
            })
    }

    fn name(&self, sheet: u32) -> &str {
        self.names
            .iter()
            .find(|(key, _)| *key == sheet)
            .map_or("", |(_, name)| name)
    }
}

impl Workbook {
    // The number of the latest move, for a `follower` of what is read now.
    pub fn moves_seen(&self) -> u64 {
        self.model.moves_seen()
    }

    // `None` when more moved since `seen` than the log holds.
    pub fn follower(&self, seen: u64) -> Option<Follower> {
        let moves = self.model.moves_since(seen)?;
        let worksheets = &self.model.get_model().workbook.worksheets;
        let names: Vec<(u32, String)> = worksheets
            .iter()
            .map(|ws| (ws.sheet_id, ws.name.clone()))
            .collect();
        let all_names = names.iter().map(|(_, name)| name.clone()).collect();
        Some(Follower {
            moves,
            names,
            all_names,
            spills: RefCell::default(),
        })
    }

    // The place and the name of the sheet of a `sheet_key`.
    pub fn sheet_of_key(&self, key: u32) -> Option<(SheetId, &str)> {
        let worksheets = &self.model.get_model().workbook.worksheets;
        (0..)
            .zip(worksheets)
            .find(|(_, ws)| ws.sheet_id == key)
            .map(|(index, ws)| (SheetId(index), ws.name.as_str()))
    }

    // For the user's own writes, once done: what waits on the cells is settled even where they
    // hold the same as before.
    pub fn log_overwritten(&mut self, sheet: SheetId, areas: impl IntoIterator<Item = Range>) {
        let cells = Arc::new(RangeSet::of(areas));
        self.log_move(sheet, CellMove::Overwritten(cells));
    }

    pub(crate) fn log_move(&mut self, sheet: SheetId, what: CellMove) {
        let sheet = self.sheet_key(sheet);
        let what = if sheet.is_some() {
            what
        } else {
            CellMove::Unknown
        };
        self.model.record_move(LoggedMove { sheet, what });
    }

    fn log_everywhere(&mut self, what: CellMove) {
        self.model.record_move(LoggedMove { sheet: None, what });
    }

    pub(crate) fn log_sheets_since(&mut self, before: &[SheetSnapshot]) {
        let now = self.sheet_states();
        let is_kept = |old: &&SheetSnapshot| now.iter().any(|sheet| sheet.id == old.id);
        for gone in before.iter().filter(|old| !is_kept(old)) {
            self.model.record_move(LoggedMove {
                sheet: Some(gone.id),
                what: CellMove::SheetDeleted,
            });
        }
        let is_named = |old: &SheetSnapshot| {
            now.iter()
                .any(|sheet| sheet.id == old.id && sheet.name == old.name)
        };
        if !before.iter().all(is_named) {
            self.log_everywhere(CellMove::SheetNames);
        }
    }

    // The moves the next undo or redo does, read while the indices of its sheets still hold.
    pub(crate) fn moves_of_step(&self, step: HistoryStep) -> Option<Vec<LoggedMove>> {
        let lines = match step {
            HistoryStep::Undo => self.model.lines_moved_by_undo(),
            HistoryStep::Redo => self.model.lines_moved_by_redo(),
        };
        lines?
            .into_iter()
            .map(|lines| {
                Some(LoggedMove {
                    sheet: Some(self.model.sheet_key(lines.sheet)?),
                    what: CellMove::Lines(line_op(lines)?),
                })
            })
            .collect()
    }

    pub(crate) fn log_step(
        &mut self,
        step: HistoryStep,
        moves: Option<Vec<LoggedMove>>,
        before: &[SheetSnapshot],
    ) {
        let Some(moves) = moves else {
            self.log_everywhere(CellMove::Unknown);
            return;
        };
        for moved in moves {
            self.model.record_move(moved);
        }
        self.log_sheets_since(before);
        if matches!(step, HistoryStep::Undo) {
            self.log_everywhere(CellMove::Undone(self.model.undo_depth()));
        }
    }
}

fn line_op(lines: MovedLines) -> Option<LineOp> {
    Some(LineOp {
        axis: if lines.rows {
            LineAxis::Row
        } else {
            LineAxis::Column
        },
        change: if lines.inserted {
            LineChange::Insert
        } else {
            LineChange::Delete
        },
        at: u32::try_from(lines.first).ok()?.checked_sub(1)?,
        count: u32::try_from(lines.count).ok()?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::collections::HashSet;

    use zenkai_types::{ColIdx, RowIdx};

    use super::*;
    use crate::error::EngineError;
    use crate::fill::FillMode;
    use crate::workbook::Engine;

    type Edit = fn(&mut Workbook) -> Result<(), EngineError>;

    const SHEET: SheetId = SheetId(0);

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn formulas(cells: &[(&str, &str)]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (a1, text) in cells {
            book.set_input(SHEET, at(a1), text).unwrap();
        }
        book
    }

    // The entry of the cell followed from before `edit`, and the one the sheet has now.
    fn followed(
        book: &mut Workbook,
        a1: &str,
        edit: impl FnOnce(&mut Workbook),
    ) -> Result<(CellEntry, CellEntry), Unfollowed> {
        let key = book.sheet_key(SHEET).unwrap();
        let (entry, seen) = (book.cell_entry(SHEET, at(a1)), book.moves_seen());
        edit(book);
        let follower = book.follower(seen).unwrap();
        let place = follower.place(key, at(a1))?;
        let entry = follower.written(key, at(a1), &entry)?;
        let (sheet, _) = book.sheet_of_key(key).unwrap();
        Ok((entry, book.cell_entry(sheet, place)))
    }

    #[test]
    fn a_followed_formula_is_the_one_the_sheet_has() {
        let texts = [
            "=A1+$A$4",
            "=SUM(A1:A6)",
            "=SUM(A:A)",
            "=SUM($2:$3)",
            "=IF(A5>1,\"A5\",Sheet1!A5)",
        ];
        for text in texts {
            for (at_row, count) in [(0, 1), (2, 3), (5, 1), (9, 2)] {
                let mut book = formulas(&[("C5", text)]);
                let (entry, now) = followed(&mut book, "C5", |book| {
                    book.insert_rows(SHEET, RowIdx::clamped(at_row), count)
                        .unwrap()
                })
                .unwrap();
                assert_eq!(entry, now, "{text} {at_row}");
            }
        }
    }

    // The cell keeps under it the place and the formula of what spills there.
    #[test]
    fn a_spill_is_followed_with_its_formula() {
        let mut book = formulas(&[("C5", "=SEQUENCE(3,1,A2)"), ("A2", "4")]);
        let edits: [Edit; 4] = [
            |book| book.insert_rows(SHEET, RowIdx::clamped(0), 2),
            |book| book.insert_columns(SHEET, ColIdx::clamped(1), 1),
            |book| book.undo(),
            |book| book.delete_rows(SHEET, RowIdx::clamped(0), 1),
        ];
        let places = ["C6", "C8", "D8", "C8"];
        for (edit, a1) in edits.into_iter().zip(places) {
            let (entry, now) = followed(&mut book, a1, |book| edit(book).unwrap()).unwrap();
            assert_ne!(now, CellEntry::default(), "{a1}");
            assert_eq!(entry, now, "{a1}");
        }
    }

    #[test]
    fn a_spill_whose_formula_was_deleted_is_not_followed() {
        let mut book = formulas(&[("C5", "=SEQUENCE(3)")]);
        let deleted = followed(&mut book, "C6", |book| {
            book.delete_rows(SHEET, RowIdx::clamped(4), 1).unwrap()
        });
        assert_eq!(deleted, Err(Unfollowed::Lost));
    }

    #[test]
    fn a_formula_that_undo_could_not_give_back_is_not_followed() {
        let mut book = formulas(&[("C9", "=SUM(A1:A6)")]);
        let deleted = followed(&mut book, "C9", |book| {
            book.delete_rows(SHEET, RowIdx::clamped(5), 1).unwrap()
        });
        assert_eq!(deleted, Err(Unfollowed::Lost));
        let inside = followed(&mut book, "C8", |book| {
            book.delete_rows(SHEET, RowIdx::clamped(2), 1).unwrap()
        });
        let (entry, now) = inside.unwrap();
        assert_eq!(entry, now);
    }

    #[test]
    fn undo_and_redo_of_lines_are_followed() {
        let mut book = formulas(&[("C5", "=A3")]);
        book.insert_rows(SHEET, RowIdx::clamped(1), 2).unwrap();
        for undo in [true, false] {
            let from = if book.input(SHEET, at("C7")).is_empty() {
                "C5"
            } else {
                "C7"
            };
            let step = |book: &mut Workbook| {
                if undo { book.undo() } else { book.redo() }.unwrap();
            };
            let (entry, now) = followed(&mut book, from, step).unwrap();
            assert_eq!(entry, now);
            assert!(now.formula().is_some());
        }
    }

    #[test]
    fn a_renamed_sheet_loses_only_the_formulas_that_name_one() {
        let mut book = formulas(&[("A1", "=B1"), ("A2", "=Sheet1!B1")]);
        let mut renamed = 0;
        for (a1, is_followed) in [("A1", true), ("A2", false)] {
            renamed += 1;
            let name = format!("Costs{renamed}");
            let after = followed(&mut book, a1, |book| {
                book.rename_sheet(SHEET, &name).unwrap()
            });
            assert_eq!(after.is_ok(), is_followed, "{a1}");
        }
    }

    #[test]
    fn a_deleted_sheet_is_not_followed_into_the_one_that_takes_its_key() {
        let mut book = formulas(&[]);
        let added = book.add_sheet().unwrap();
        let (key, seen) = (book.sheet_key(added).unwrap(), book.moves_seen());
        book.delete_sheet(added).unwrap();
        let again = book.add_sheet().unwrap();
        assert_eq!(book.sheet_key(again), Some(key));
        assert_eq!(
            book.follower(seen).unwrap().follows(key, 0),
            Err(Unfollowed::Gone)
        );
    }

    #[test]
    fn a_step_undone_past_the_write_is_not_followed() {
        let mut book = formulas(&[("A1", "1")]);
        let key = book.sheet_key(SHEET).unwrap();
        let (depth, seen) = (book.undo_depth(), book.moves_seen());
        book.set_input(SHEET, at("B1"), "2").unwrap();
        book.undo().unwrap();
        assert_eq!(book.follower(seen).unwrap().follows(key, depth), Ok(()));
        book.undo().unwrap();
        assert_eq!(
            book.follower(seen).unwrap().follows(key, depth),
            Err(Unfollowed::Gone)
        );
    }

    #[test]
    fn a_cell_the_user_wrote_is_gone_from_where_it_was_then() {
        let mut book = formulas(&[("A5", "7"), ("A6", "7")]);
        let (key, seen) = (book.sheet_key(SHEET).unwrap(), book.moves_seen());
        book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
        book.log_overwritten(SHEET, [Range::single(at("A7"))]);
        book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
        let follower = book.follower(seen).unwrap();
        assert_eq!(follower.place(key, at("A5")), Ok(at("A7")));
        assert_eq!(follower.place(key, at("A6")), Err(Unfollowed::Gone));
        assert!(!follower.is_still());
    }

    #[test]
    fn a_fill_writes_over_every_cell_past_its_source() {
        let fills: [Edit; 2] = [
            |book| book.fill(SHEET, Range::new(at("C1"), at("C300")), true),
            |book| {
                let target = Range::new(at("C1"), at("C300"));
                book.extend(SHEET, Range::single(at("C1")), target, FillMode::Auto)
            },
        ];
        for fill in fills {
            let mut book = formulas(&[("C1", "=$A1*2")]);
            let (key, seen) = (book.sheet_key(SHEET).unwrap(), book.moves_seen());
            fill(&mut book).unwrap();
            let follower = book.follower(seen).unwrap();
            assert_eq!(follower.place(key, at("C1")), Ok(at("C1")));
            for a1 in ["C2", "C300"] {
                assert_eq!(follower.place(key, at(a1)), Err(Unfollowed::Gone));
            }
            assert_eq!(follower.place(key, at("C301")), Ok(at("C301")));
        }
    }

    #[test]
    fn the_target_of_a_cut_is_overwritten_and_its_source_changed_places() {
        let mut book = formulas(&[("A1", "1"), ("C1", "3")]);
        let (key, seen) = (book.sheet_key(SHEET).unwrap(), book.moves_seen());
        let copied = book.copy(SHEET, Range::single(at("A1"))).unwrap();
        book.paste(SHEET, at("C1"), &copied, true).unwrap();
        let follower = book.follower(seen).unwrap();
        assert_eq!(follower.place(key, at("A1")), Err(Unfollowed::Lost));
        assert_eq!(follower.place(key, at("C1")), Err(Unfollowed::Gone));
    }

    #[test]
    fn a_cell_under_a_spill_stays_when_the_user_writes_its_formula_again() {
        let mut book = formulas(&[("C5", "=SEQUENCE(3)")]);
        let kept = followed(&mut book, "C6", |book| {
            book.set_input(SHEET, at("C5"), "=SEQUENCE(3)").unwrap();
            book.log_overwritten(SHEET, [Range::single(at("C5"))]);
        });
        let (entry, now) = kept.unwrap();
        assert_eq!(entry, now);
    }

    // Every other cell of column A, from A1.
    fn every_other(count: usize) -> impl Iterator<Item = Range> {
        let rows = (0..).step_by(2).take(count);
        rows.map(|row| Range::single(CellPos::new(RowIdx::clamped(row), ColIdx::clamped(0))))
    }

    #[test]
    fn a_write_over_many_areas_is_one_move() {
        let mut book = formulas(&[]);
        let (key, seen) = (book.sheet_key(SHEET).unwrap(), book.moves_seen());
        book.log_overwritten(SHEET, every_other(50_000));
        assert_eq!(book.moves_seen(), seen + 1);
        let follower = book.follower(seen).unwrap();
        for a1 in ["A1", "A3", "A99999"] {
            assert_eq!(follower.place(key, at(a1)), Err(Unfollowed::Gone));
        }
        for a1 in ["A2", "A99998", "A100001", "B1"] {
            assert_eq!(follower.place(key, at(a1)), Ok(at(a1)));
        }
    }

    #[test]
    fn past_the_budget_of_areas_the_oldest_writes_leave_the_log() {
        let mut book = formulas(&[]);
        let seen = book.moves_seen();
        for _ in 0..2 {
            book.log_overwritten(SHEET, every_other(MAX_LOGGED_AREAS / 2));
        }
        assert!(book.follower(seen).is_some());
        book.log_overwritten(SHEET, every_other(1));
        assert!(book.follower(seen).is_none());
        assert!(book.follower(seen + 1).is_some());
        book.log_overwritten(SHEET, every_other(MAX_LOGGED_AREAS));
        assert!(book.follower(seen + 2).is_none());
        assert!(book.follower(seen + 3).is_some());
    }

    #[test]
    fn a_write_past_the_budget_of_areas_is_logged_alone() {
        let mut book = formulas(&[]);
        let seen = book.moves_seen();
        let other = Range::parse_a1("C1").unwrap();
        book.log_overwritten(SHEET, every_other(MAX_LOGGED_AREAS).chain([other]));
        assert!(book.follower(seen).is_some());
    }

    #[test]
    fn a_cut_or_a_sort_that_was_refused_moved_nothing() {
        let mut book = formulas(&[("B1", "1"), ("B2", "2"), ("B3", "3")]);
        book.model
            .set_user_array_formula(0, 1, 1, 1, 3, "=B1:B3*2")
            .unwrap();
        let seen = book.moves_seen();
        let copied = book.copy(SHEET, Range::new(at("B1"), at("B2"))).unwrap();
        assert!(book.paste(SHEET, at("A2"), &copied, true).is_err());
        let sorted = Range::new(at("B1"), at("B3"));
        let same_row_twice = [(1, 2), (1, 3)];
        assert!(
            book.apply_row_moves(SHEET, sorted, &same_row_twice, &HashSet::new())
                .is_err()
        );
        assert_eq!(book.moves_seen(), seen);
    }

    #[test]
    fn a_cut_taken_back_with_its_step_moved_nothing() {
        let mut book = formulas(&[("A1", "1"), ("A2", "2")]);
        let seen = book.moves_seen();
        let copied = book.copy(SHEET, Range::single(at("A1"))).unwrap();
        let refused = book.as_one_undo_step_or_nothing(|book| {
            book.paste(SHEET, at("A2"), &copied, true)?;
            Err::<(), _>(EngineError::PastSheetEdge)
        });
        assert!(refused.is_err());
        assert_eq!(book.input(SHEET, at("A2")), "2");
        assert_eq!(book.moves_seen(), seen);
    }

    #[test]
    fn a_cell_among_others_that_changed_places_is_lost_and_a_deleted_one_is_gone() {
        let mut book = formulas(&[("A1", "2"), ("A2", "1"), ("A5", "7")]);
        let (key, seen) = (book.sheet_key(SHEET).unwrap(), book.moves_seen());
        let sorted = Range::new(at("A1"), at("A2"));
        book.sort(SHEET, sorted, at("A1").col, false).unwrap();
        book.delete_rows(SHEET, RowIdx::clamped(4), 1).unwrap();
        let follower = book.follower(seen).unwrap();
        assert_eq!(follower.place(key, at("A2")), Err(Unfollowed::Lost));
        assert_eq!(follower.place(key, at("A5")), Err(Unfollowed::Gone));
        assert_eq!(follower.place(key, at("A6")), Ok(at("A5")));
    }
}
