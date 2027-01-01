use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::file::Unsupported;
use crate::model::HistoryStep;
use crate::sheet_elements::{Elements, ShownBefore};
use crate::sheet_settings::{Indexed, SheetSettings};
use crate::table_shift::SheetTables;

// What a row or column move took from one sheet. Exchanged with the sheet's settings by
// every undo and redo of the move, so the other side of the exchange is what it took next.
#[derive(Clone, Debug, Default)]
pub(crate) struct Taken {
    pub(crate) rows: Option<Indexed>,
    pub(crate) columns: Option<Indexed>,
    pub(crate) elements: Option<Elements>,
    pub(crate) display_notes: ShownBefore,
}

impl Taken {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_none()
            && self.columns.is_none()
            && self.elements.is_none()
            && self.display_notes.is_none()
    }

    pub(crate) fn exchange(self, settings: &mut SheetSettings) -> Taken {
        Taken {
            rows: self
                .rows
                .map(|rows| std::mem::replace(&mut settings.rows, rows)),
            columns: self
                .columns
                .map(|columns| std::mem::replace(&mut settings.columns, columns)),
            elements: self.elements.map(|mut elements| {
                elements.set_display_notes(settings.elements.take_display_notes());
                let mut previous = std::mem::replace(&mut settings.elements, elements);
                previous.clear_display_notes();
                previous
            }),
            display_notes: self
                .display_notes
                .map(|notes| settings.elements.replace_display_notes(notes)),
        }
    }

    // Each part is what a move found before it changed that part, so the first move that
    // took a part holds what the step started from.
    fn keep_first(&mut self, later: Taken) {
        self.rows = self.rows.take().or(later.rows);
        self.columns = self.columns.take().or(later.columns);
        self.elements = self.elements.take().or(later.elements);
        self.display_notes = self.display_notes.take().or(later.display_notes);
    }
}

// A kind a move recorded as lost, with the loss count it had before (`None` if it had
// none), so undoing the move can put that back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LostKind {
    pub(crate) kind: Unsupported,
    pub(crate) before: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MoveTaken {
    // The model's undo depth before the step that moved.
    pub(crate) from: usize,
    pub(crate) sheets: Vec<(u32, Taken)>,
    pub(crate) tables: Vec<(u32, Option<SheetTables>)>,
    pub(crate) kinds: Vec<LostKind>,
}

// Tables removed when a sheet is deleted, keyed by the model's undo depth before the delete
// so undoing and redoing that step swaps them back.
#[derive(Clone, Debug)]
pub(crate) struct DeletedSheetTables {
    pub(crate) id: u32,
    pub(crate) from: usize,
    pub(crate) tables: Option<SheetTables>,
}

impl MoveTaken {
    fn followed_by(mut self, later: MoveTaken) -> MoveTaken {
        for (id, taken) in later.sheets {
            match self.sheets.iter_mut().find(|(own, _)| *own == id) {
                Some((_, first)) => first.keep_first(taken),
                None => self.sheets.push((id, taken)),
            }
        }
        for (id, saved) in later.tables {
            if !self.tables.iter().any(|(own, _)| *own == id) {
                self.tables.push((id, saved));
            }
        }
        for lost in later.kinds {
            if !self.kinds.iter().any(|own| own.kind == lost.kind) {
                self.kinds.push(lost);
            }
        }
        self
    }
}

// What each row or column move took, for the undo and redo of that move. The entries line
// up with the steps that move rows or columns in the model's own history: the moves made
// while a step is open are folded into one entry as they come, and only a new edit empties
// the redo side.
#[derive(Clone, Debug, Default)]
pub(crate) struct Moves {
    undone: Vec<MoveTaken>,
    redone: Vec<MoveTaken>,
    // The count of entries when the open step began. Folding each move in as it comes keeps
    // one snapshot per sheet for the whole step, however many moves it makes.
    step_from: Option<usize>,
}

impl Moves {
    pub(crate) fn push(&mut self, taken: MoveTaken) {
        // An open group may still be abandoned, leaving the model's redo stack intact.
        if self.step_from.is_none() {
            self.redone.clear();
        }
        if self.step_entry().is_some()
            && let Some(entry) = self.undone.last_mut()
        {
            *entry = std::mem::take(entry).followed_by(taken);
        } else {
            self.undone.push(taken);
        }
    }

    // The entry the open step has made so far, if it has moved anything yet.
    fn step_entry(&self) -> Option<&MoveTaken> {
        let from = self.step_from?;
        self.undone.get(from..)?.last()
    }

    // Whether the open step already holds what the sheet's tables were when it began, so a
    // later move of the step does not record them.
    pub(crate) fn step_holds_tables_of(&self, sheet_id: u32) -> bool {
        self.step_entry()
            .is_some_and(|entry| entry.tables.iter().any(|(id, _)| *id == sheet_id))
    }

    pub(crate) fn redo_emptied(&mut self) {
        self.redone.clear();
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.undone.len()
    }

    pub(crate) fn open_step(&mut self) {
        self.step_from = Some(self.undone.len());
    }

    pub(crate) fn close_step(&mut self) {
        if let Some(from) = self.step_from.take()
            && self.undone.len() > from
        {
            self.redone.clear();
        }
    }

    pub(crate) fn abandon_step(&mut self) -> Option<MoveTaken> {
        let from = self.step_from.take()?;
        (self.undone.len() > from)
            .then(|| self.undone.pop())
            .flatten()
    }

    pub(crate) fn pop(&mut self, step: HistoryStep) -> Option<MoveTaken> {
        match step {
            HistoryStep::Undo => self.undone.pop(),
            HistoryStep::Redo => self.redone.pop(),
        }
    }

    pub(crate) fn push_inverse(&mut self, step: HistoryStep, inverse: MoveTaken) {
        match step {
            HistoryStep::Undo => self.redone.push(inverse),
            HistoryStep::Redo => self.undone.push(inverse),
        }
    }

    pub(crate) fn forgo(&mut self, step: HistoryStep) {
        if let Some(MoveTaken { from, .. }) = self.pop(step) {
            let nothing = MoveTaken {
                from,
                ..MoveTaken::default()
            };
            self.push_inverse(step, nothing);
        }
    }

    // The entry the step after the depth `from` left, for its undo or for its redo.
    pub(crate) fn of_step(&self, step: HistoryStep, from: usize) -> Option<&MoveTaken> {
        let entries = match step {
            HistoryStep::Undo => &self.undone,
            HistoryStep::Redo => &self.redone,
        };
        entries.last().filter(|taken| taken.from == from)
    }

    // The model dropped the steps before `bottom`. Called with no step open, whose entry is
    // found by its place.
    pub(crate) fn drop_before(&mut self, bottom: usize) {
        drop_before(&mut self.undone, bottom, |taken| taken.from);
    }
}

// Drops the entries of the steps below `bottom`, which no undo reaches any more. The entries
// are in the order of their steps.
pub(crate) fn drop_before<T>(entries: &mut Vec<T>, bottom: usize, from: impl Fn(&T) -> usize) {
    let gone = entries.partition_point(|entry| from(entry) < bottom);
    entries.drain(..gone);
}

// How many times an undo or redo put each kind of element back into each sheet (by sheet
// id) since the last save into the workbook's own file that succeeded. A save warns about
// those among them that it cannot write, once. Shared with the snapshot so that save can
// forget what it saw without the workbook's lock.
#[derive(Clone, Debug, Default)]
pub(crate) struct Restored(Arc<Mutex<Counts>>);

pub(crate) type Counts = BTreeMap<u32, BTreeMap<Unsupported, u64>>;

impl Restored {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn add(&self, sheet_id: u32, kinds: BTreeSet<Unsupported>) {
        let mut counts = self.counts();
        let sheet = counts.entry(sheet_id).or_default();
        for kind in kinds {
            *sheet.entry(kind).or_default() += 1;
        }
    }

    pub(crate) fn of(&self, sheet_id: u32) -> BTreeSet<Unsupported> {
        self.counts()
            .get(&sheet_id)
            .map(|sheet| sheet.keys().copied().collect())
            .unwrap_or_default()
    }

    pub(crate) fn seen(&self) -> Counts {
        self.counts().clone()
    }

    // Takes back only the counts `seen` holds, so a restore made after the snapshot keeps
    // its warning even when its kind was already there.
    pub(crate) fn forget(&self, seen: &Counts) {
        let mut counts = self.counts();
        for (sheet_id, gone) in seen {
            let Some(sheet) = counts.get_mut(sheet_id) else {
                continue;
            };
            for (kind, seen_count) in gone {
                if let Some(count) = sheet.get_mut(kind) {
                    *count = count.saturating_sub(*seen_count);
                }
            }
            sheet.retain(|_, count| *count > 0);
        }
        counts.retain(|_, sheet| !sheet.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::{MoveTaken, Moves};
    use crate::table_shift::SheetTables;

    fn tables_of(sheet_id: u32) -> MoveTaken {
        MoveTaken {
            tables: vec![(
                sheet_id,
                Some(SheetTables::Unmanaged {
                    dropped_by_move: false,
                }),
            )],
            ..MoveTaken::default()
        }
    }

    #[test]
    fn only_the_open_step_holds_the_tables_it_took() {
        let mut moves = Moves::default();
        moves.push(tables_of(1));
        moves.open_step();
        assert!(!moves.step_holds_tables_of(1));
        moves.push(tables_of(2));
        assert!(moves.step_holds_tables_of(2));
        assert!(!moves.step_holds_tables_of(1));
        moves.close_step();
        assert!(!moves.step_holds_tables_of(2));
    }
}
