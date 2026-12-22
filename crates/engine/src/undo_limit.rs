use std::sync::Arc;

use crate::workbook::Workbook;

// What the undo and redo steps of a workbook may hold together. On a machine of 8 GB the
// budget of 60 % (`docs/SPEC.md`) is 4.8 GB; opening the largest file peaks at 2.6 GB of it
// (1.3 times 2 GB), and the history takes half of what is left, so the other half stays for
// the copies an edit makes while it runs.
pub(crate) const UNDO_HISTORY_BYTES: usize = 1024 * 1024 * 1024;

impl Workbook {
    // Replaces the limit a workbook starts with, dropping the oldest steps past it. A
    // hibernated workbook wakes with the limit it started with.
    pub fn limit_undo_history(&mut self, bytes: usize) {
        self.model.limit_history(bytes);
        self.forget_dropped_steps();
    }

    pub fn undo_history_bytes(&self) -> usize {
        self.model.history_bytes()
    }

    pub fn can_undo(&self) -> bool {
        self.model.can_undo() || self.ignored.can_undo(self.model.undo_depth())
    }

    pub fn can_redo(&self) -> bool {
        self.model.can_redo() || self.ignored.can_redo(self.model.undo_depth())
    }

    // What is kept beside the model for the undo of the steps it dropped. Called with no edit
    // group open.
    pub(crate) fn forget_dropped_steps(&mut self) {
        let bottom = self.model.dropped_steps();
        self.carried.steps_dropped(bottom);
        if self.ignored.holds_steps_before(bottom) {
            Arc::make_mut(&mut self.ignored).drop_before(bottom);
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, RowIdx, SheetId};

    use crate::workbook::{Engine, Workbook};

    const SHEET: SheetId = SheetId(0);

    #[test]
    fn what_is_kept_for_a_dropped_move_goes_with_its_step() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, CellPos::default(), "1").unwrap();
        for _ in 0..5 {
            book.insert_rows(SHEET, RowIdx::default(), 1).unwrap();
        }
        assert_eq!(book.carried.moves_taken(), 5);
        book.limit_undo_history(1);
        assert_eq!(book.carried.moves_taken(), 1);
        book.insert_rows(SHEET, RowIdx::default(), 1).unwrap();
        book.undo().unwrap();
        assert_eq!(book.carried.moves_taken(), 0);
        book.redo().unwrap();
        assert_eq!(book.carried.moves_taken(), 1);
        book.undo().unwrap();
        assert!(!book.can_undo());
    }

    // The limit is exact: the byte that passes it drops a step, and none before it.
    #[test]
    fn a_history_at_its_limit_keeps_every_step() {
        let mut book = Workbook::new_empty().unwrap();
        for text in ["1", "2", "3"] {
            book.set_input(SHEET, CellPos::default(), text).unwrap();
        }
        let bytes = book.undo_history_bytes();
        book.limit_undo_history(bytes);
        assert_eq!(book.model.dropped_steps(), 0);
        book.limit_undo_history(bytes - 1);
        assert_eq!(book.model.dropped_steps(), 1);
    }
}
