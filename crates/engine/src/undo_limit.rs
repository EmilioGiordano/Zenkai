use std::sync::Arc;

use crate::kept_beside::Weight;
use crate::model::HistoryStep;
use crate::workbook::Workbook;

// What the undo and redo steps of a workbook may hold together. On a machine of 8 GB the
// budget of 60 % (`docs/SPEC.md`) is 4.8 GB; opening the largest file peaks at 2.6 GB of it
// (1.3 times 2 GB), and the history takes half of what is left, so the other half stays for
// the copies an edit makes while it runs and for the steps it dropped, kept until the next.
pub(crate) const UNDO_HISTORY_BYTES: usize = 1024 * 1024 * 1024;

impl Workbook {
    // Replaces the limit a workbook starts with, dropping the oldest steps past it. A
    // hibernated workbook wakes with the limit it started with.
    pub fn limit_undo_history(&mut self, bytes: usize) {
        self.model.limit_history(bytes);
        self.forget_dropped_steps();
    }

    // Called before each edit the user makes: the steps the one before it dropped are freed
    // here, so they do not stay in memory while this one builds its own.
    pub fn start_edit(&mut self) {
        if self.held_step == Some(self.model.undo_depth()) {
            return;
        }
        self.held_step = None;
        self.model.free_dropped_steps();
        self.forget_dropped_steps();
    }

    // For a command that a later edit may take back: the start of that edit frees nothing.
    pub fn hold_dropped_steps(&mut self) {
        self.held_step = Some(self.model.undo_depth());
    }

    // The command is kept after all, so the next edit frees them as after any other.
    pub fn release_dropped_steps(&mut self) {
        self.held_step = None;
    }

    pub fn undo_history_bytes(&self) -> usize {
        self.model.history_bytes()
    }

    // How many steps undo can no longer reach.
    pub fn dropped_undo_steps(&self) -> usize {
        self.model.dropped_steps()
    }

    pub fn can_undo(&self) -> bool {
        self.model.can_undo() || self.ignored.can_undo(self.model.undo_depth())
    }

    pub fn can_redo(&self) -> bool {
        self.model.can_redo() || self.ignored.can_redo(self.model.undo_depth())
    }

    // Counts what is kept outside the model for its next undo, or redo, as part of that step.
    pub(crate) fn weigh_step(&mut self, step: HistoryStep) {
        let depth = self.model.undo_depth();
        let from = match step {
            HistoryStep::Undo if self.model.can_undo() => depth - 1,
            HistoryStep::Redo if self.model.can_redo() => depth,
            HistoryStep::Undo | HistoryStep::Redo => return,
        };
        let mut weight = Weight::default();
        self.carried.weigh_step(step, from, &mut weight);
        self.ignored.weigh_step(step, from, &mut weight);
        self.model.weigh_step(step, weight.bytes());
    }

    // What is kept beside the model for the undo of the steps nothing can give back. Called
    // with no edit group open.
    pub(crate) fn forget_dropped_steps(&mut self) {
        let bottom = self.model.forgotten_steps();
        self.carried.steps_dropped(bottom);
        if self.ignored.holds_steps_before(bottom) {
            Arc::make_mut(&mut self.ignored).drop_before(bottom);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ironcalc::base::UserModel;
    use zenkai_types::{CellPos, RowIdx, SheetId};

    use super::UNDO_HISTORY_BYTES;
    use crate::model::CachedModel;
    use crate::workbook::{Engine, Workbook};

    const SHEET: SheetId = SheetId(0);

    fn written() -> CellPos {
        CellPos::parse_a1("Z50").unwrap()
    }

    // Any step after these passes the limit.
    pub(crate) fn fill_history(book: &mut Workbook) {
        for text in ["1", "2", "3"] {
            book.set_input(SHEET, written(), text).unwrap();
        }
        book.limit_undo_history(book.undo_history_bytes());
        assert_eq!(book.dropped_undo_steps(), 0);
    }

    pub(crate) fn assert_history_whole(book: &mut Workbook) {
        assert!(!book.can_redo());
        assert_eq!(book.dropped_undo_steps(), 0);
        for left in ["2", "1", ""] {
            book.undo().unwrap();
            assert_eq!(book.input(SHEET, written()), left);
        }
    }

    #[test]
    fn a_new_an_imported_an_opened_and_a_woken_workbook_have_the_limit() {
        let limit = |book: &Workbook| book.model.history_limit();
        let mut book = Workbook::new_empty().unwrap();
        assert_eq!(limit(&book), UNDO_HISTORY_BYTES);
        let imported = Workbook::from_inputs_with_text(&[vec!["1".to_string()]], |_| false);
        assert_eq!(limit(&imported.unwrap()), UNDO_HISTORY_BYTES);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
        let opened = crate::open_xlsx(&path).unwrap().workbook;
        assert_eq!(limit(&opened), UNDO_HISTORY_BYTES);

        book.limit_undo_history(1);
        let dump = dir.path().join("book.zkh");
        let kept = book.hibernate(&dump).unwrap();
        assert_eq!(
            limit(&Workbook::wake(&dump, &kept).unwrap()),
            UNDO_HISTORY_BYTES
        );
    }

    #[test]
    fn a_model_that_comes_with_a_history_past_the_limit_keeps_it_until_an_edit() {
        let mut model = UserModel::new_empty("Book1", "en", "UTC", "en").unwrap();
        for text in ["1", "2", "3"] {
            model.set_user_input(0, 1, 1, text).unwrap();
        }
        model.weigh_undo_step(UNDO_HISTORY_BYTES);
        let dump = model.to_bytes_with_history().unwrap();
        let woken = UserModel::from_bytes_with_history(&dump, "en").unwrap();
        assert!(woken.history_bytes() > UNDO_HISTORY_BYTES);
        assert_eq!(CachedModel::new(woken).dropped_steps(), 0);
    }

    // The size of the step that deletes a sheet, then of the history once the delete is
    // undone and once it is redone, less what was there before.
    fn deleted_sheet_bytes(ignored: bool) -> [usize; 3] {
        let rows: Vec<Vec<String>> = (0..1000)
            .map(|row| vec![if row % 2 == 0 { "7" } else { "" }.to_string()])
            .collect();
        let mut book = Workbook::from_inputs_with_text(&rows, |_| true).unwrap();
        if ignored {
            let cells = book.filled_cells(SHEET);
            assert_eq!(book.ignore_number_text(SHEET, &cells, false).unwrap(), 500);
        }
        book.add_sheet().unwrap();
        let before = book.undo_history_bytes();
        book.delete_sheet(SHEET).unwrap();
        let deleted = book.undo_history_bytes() - before;
        book.undo().unwrap();
        let undone = book.undo_history_bytes() - before;
        book.redo().unwrap();
        [deleted, undone, book.undo_history_bytes() - before]
    }

    #[test]
    fn the_ignores_of_a_deleted_sheet_count_while_the_step_holds_them() {
        let [deleted, undone, redone] = deleted_sheet_bytes(true);
        let [plain, ..] = deleted_sheet_bytes(false);
        let ignores = 500 * size_of::<zenkai_types::Range>();
        assert!(deleted >= plain + ignores, "{deleted} {plain}");
        assert!(undone <= deleted - ignores, "the sheet holds them again");
        assert_eq!(redone, deleted);
    }

    fn opened(fill: impl FnOnce(&mut rust_xlsxwriter::Worksheet)) -> Workbook {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.xlsx");
        let mut source = rust_xlsxwriter::Workbook::new();
        fill(source.add_worksheet());
        source.save(&path).unwrap();
        crate::open_xlsx_with(&path, crate::XlsxReader::Fast)
            .unwrap()
            .workbook
    }

    #[test]
    fn the_elements_a_move_took_count_once_and_follow_its_step() {
        use rust_xlsxwriter::{DataValidation, DataValidationRule};
        let mut book = opened(|sheet| {
            for row in 10..310 {
                let rule = DataValidationRule::Between(1, 1000 + i32::try_from(row).unwrap());
                let rule = DataValidation::new().allow_whole_number(rule);
                sheet.add_data_validation(row, 1, row, 1, &rule).unwrap();
            }
        });
        let elements = 300 * 60;
        book.insert_rows(SHEET, RowIdx::default(), 1).unwrap();
        let one = book.undo_history_bytes();
        assert!(one > elements, "{one}");
        book.insert_rows(SHEET, RowIdx::default(), 1).unwrap();
        assert!(book.undo_history_bytes() < one + elements);
        book.undo().unwrap();
        book.undo().unwrap();
        assert!(book.undo_history_bytes() < elements, "the sheet holds them");
        book.redo().unwrap();
        assert!(book.undo_history_bytes().abs_diff(one) < 1000);
    }

    #[test]
    fn the_validations_a_renamed_sheet_changed_count_and_go_with_their_step() {
        use rust_xlsxwriter::{DataValidation, Formula};
        let mut book = opened(|sheet| {
            for row in 10..310 {
                let list = Formula::new("=Sheet1!$A$1:$A$3");
                let rule = DataValidation::new().allow_list_formula(list);
                sheet.add_data_validation(row, 1, row, 1, &rule).unwrap();
            }
        });
        let texts = 300 * 60;
        book.rename_sheet(SHEET, "First").unwrap();
        let one = book.undo_history_bytes();
        assert!(one > texts, "{one}");
        book.rename_sheet(SHEET, "Again").unwrap();
        let two = book.undo_history_bytes();
        assert!(two > one + texts, "{one} {two}");
        book.undo().unwrap();
        assert!(book.undo_history_bytes().abs_diff(two) < 1000);
        book.redo().unwrap();
        assert!(book.undo_history_bytes().abs_diff(two) < 1000);

        book.limit_undo_history(one + 1000);
        assert_eq!(book.dropped_undo_steps(), 1);
        book.undo().unwrap();
        assert!(!book.can_undo());
        book.undo().unwrap();
        let settings = book.carried.get(book.model.sheet_key(0).unwrap()).unwrap();
        let mut out = Vec::new();
        let place = crate::sheet_elements::Place::BeforePrint;
        settings.elements.write_at(&mut out, place).unwrap();
        let written = String::from_utf8(out).unwrap();
        assert!(written.contains("First!$A$1:$A$3"), "{written}");
        assert!(!written.contains("Again!") && !written.contains("Sheet1!"));
    }

    // The table is written anew by every move, so each step holds a text of its own.
    #[test]
    fn line_edits_on_a_sheet_with_a_large_table_stay_inside_the_limit() {
        let mut book = opened(|sheet| {
            let table = rust_xlsxwriter::Table::new();
            sheet.add_table(0, 0, 5, 199, &table).unwrap();
        });
        let insert = |book: &mut Workbook| {
            book.insert_rows(SHEET, RowIdx::default(), 1).unwrap();
        };
        insert(&mut book);
        let one = book.undo_history_bytes();
        assert!(one > 200 * 20, "{one}");
        let limit = one * 10;
        book.limit_undo_history(limit);
        for _ in 0..60 {
            insert(&mut book);
            assert!(book.undo_history_bytes() <= limit);
        }
        assert!(book.dropped_undo_steps() > 40);
        // Those of the steps the last insert dropped are kept until the next edit.
        assert!(book.carried.moves_taken() <= 61 - book.dropped_undo_steps() + 2);
        while book.can_undo() {
            book.undo().unwrap();
        }
        assert!(book.undo_history_bytes() > one, "the redo steps count");
        let below = CellPos::parse_a1("A20").unwrap();
        book.set_input(SHEET, below, "1").unwrap();
        assert!(book.undo_history_bytes() < one);
    }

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
        // The step an edit drops can come back until the next one.
        for _ in 0..2 {
            book.insert_rows(SHEET, RowIdx::default(), 1).unwrap();
            assert_eq!(book.carried.moves_taken(), 2);
        }
        book.undo().unwrap();
        assert!(!book.can_undo());
        assert_eq!(book.carried.moves_taken(), 1);
        book.set_input(SHEET, CellPos::default(), "2").unwrap();
        assert_eq!(book.carried.moves_taken(), 0);
    }

    #[test]
    fn the_start_of_an_edit_frees_the_dropped_steps_unless_they_are_held() {
        for held in [true, false] {
            let mut book = Workbook::new_empty().unwrap();
            fill_history(&mut book);
            let depth = book.undo_depth();
            book.set_input(SHEET, CellPos::default(), "preview")
                .unwrap();
            if held {
                book.hold_dropped_steps();
            }
            book.start_edit();
            assert_eq!(book.model.forgotten_steps() == 0, held);
            book.take_back_past(depth).unwrap();
            assert_eq!(book.dropped_undo_steps() == 0, held);
        }
    }

    #[test]
    fn a_kept_command_is_held_no_longer_at_the_start_of_the_next_edit() {
        let mut book = Workbook::new_empty().unwrap();
        fill_history(&mut book);
        book.set_input(SHEET, CellPos::default(), "kept").unwrap();
        book.hold_dropped_steps();
        book.release_dropped_steps();
        assert_eq!(book.model.forgotten_steps(), 0);
        book.start_edit();
        assert!(book.dropped_undo_steps() > 0);
        assert_eq!(book.model.forgotten_steps(), book.dropped_undo_steps());
    }

    #[test]
    fn a_held_step_that_was_kept_is_held_no_longer_after_the_next_edit() {
        let mut book = Workbook::new_empty().unwrap();
        fill_history(&mut book);
        book.set_input(SHEET, CellPos::default(), "kept").unwrap();
        book.hold_dropped_steps();
        for text in ["next", "last"] {
            book.start_edit();
            book.set_input(SHEET, CellPos::default(), text).unwrap();
        }
        book.start_edit();
        assert_eq!(book.model.forgotten_steps(), book.dropped_undo_steps());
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
