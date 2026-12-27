use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui_kit::*;
use zenkai_engine::{EngineError, SplitDone, TextToColumns, Workbook};
use zenkai_i18n::t;
use zenkai_types::{SheetId, WorkbookId};

use super::remove_duplicates::Origin;
use super::text_columns::{Phase, Session, SplitOutcome, SplitSlot, Splitting};
use super::text_columns_report::result_text;
use super::{Severity, Workspace};
use crate::job_pill::LongJob;

#[derive(Debug, PartialEq, Eq)]
enum Settled {
    Unchanged,
    Cancelled,
    Done(SplitDone),
}

fn settle(outcome: SplitOutcome, edits_still_queued: bool) -> Option<Settled> {
    match outcome {
        SplitOutcome::Waiting if edits_still_queued => None,
        SplitOutcome::Waiting | SplitOutcome::Failed => Some(Settled::Unchanged),
        SplitOutcome::Cancelled => Some(Settled::Cancelled),
        SplitOutcome::Done(done) => Some(Settled::Done(done)),
    }
}

fn run_split(
    workbook: &mut Workbook,
    sheet: SheetId,
    job: &TextToColumns,
    stop: &AtomicBool,
    slot: &SplitSlot,
) -> Result<(), EngineError> {
    match workbook.text_to_columns(sheet, job, stop, &AtomicU32::new(0)) {
        Ok(done) => {
            slot.fill(SplitOutcome::Done(done));
            Ok(())
        }
        Err(EngineError::Cancelled) => {
            slot.fill(SplitOutcome::Cancelled);
            Ok(())
        }
        Err(error) => {
            slot.fill(SplitOutcome::Failed);
            Err(error)
        }
    }
}

impl Workspace {
    pub(super) fn dismiss_text_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Confirming {
            return;
        }
        wizard.phase = Phase::Editing;
        wizard.plan = None;
        let focus = wizard.finish_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn confirm_text_to_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Confirming {
            return;
        }
        let (Some(job), Some(_), origin) = (wizard.job.clone(), wizard.plan, wizard.origin) else {
            return;
        };
        self.start_text_split(job, origin, window, cx);
    }

    // The wizard leaves the session before the edit is queued: while it is Scanning or
    // Confirming it blocks edits, this one included. Nothing runs between the two steps, so no
    // other edit can queue first, and the wizard comes back as it was when the edit is refused.
    pub(super) fn start_text_split(
        &mut self,
        job: TextToColumns,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        if !origin.is_current(document) {
            self.text_columns = Session::Idle;
            self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        let sheet = origin.sheet;
        let id = origin.document;
        let mark = document.edit_mark();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let slot = SplitSlot::new();
        let filled = slot.clone();
        let mut session = std::mem::take(&mut self.text_columns);
        let queued = self.edit_on(sheet, window, cx, move |workbook, sheet| {
            run_split(workbook, sheet, &job, &stop, &filled)
        });
        if !queued {
            if let Session::Open(wizard) = &mut session {
                wizard.phase = Phase::Editing;
                wizard.plan = None;
                let focus = wizard.finish_focus.clone();
                window.focus(&focus, cx);
            }
            self.text_columns = session;
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            cx.notify();
            return;
        }
        self.text_splitting = Some(Splitting {
            document: id,
            slot,
            mark,
            origin,
            cancel,
        });
        self.start_long_job(LongJob::SplittingColumns, cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn finish_text_split(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(splitting) = self
            .text_splitting
            .as_ref()
            .filter(|splitting| splitting.document == id)
        else {
            return;
        };
        let queued = self
            .documents
            .get(id)
            .is_some_and(|document| document.has_pending());
        let Some(settled) = settle(splitting.slot.read(), queued) else {
            return;
        };
        let Some(splitting) = self.text_splitting.take() else {
            return;
        };
        self.end_long_job(LongJob::SplittingColumns, cx);
        match settled {
            Settled::Unchanged => self.forget_text_split(id, &splitting),
            Settled::Cancelled => {
                self.forget_text_split(id, &splitting);
                self.notify(Severity::Info, t!("ttc.cancelled"), cx);
            }
            Settled::Done(done) => {
                self.notify(Severity::Info, result_text(&done.plan), cx);
                let current = self.documents.active().is_some_and(|document| {
                    document.id == splitting.origin.document
                        && document.sheet == splitting.origin.sheet
                });
                if current {
                    self.grid.update(cx, |grid, cx| {
                        grid.select(done.plan.block.start, done.plan.block.end, cx);
                    });
                    self.refocus_grid = true;
                }
            }
        }
    }

    fn forget_text_split(&mut self, id: WorkbookId, splitting: &Splitting) {
        if let Some(document) = self.documents.get_mut(id) {
            document.forget_unchanged_edit(splitting.mark);
        }
        self.retitle = true;
    }

    pub(super) fn abandon_text_split(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .text_splitting
            .as_ref()
            .is_some_and(|splitting| splitting.document == id)
        {
            self.text_splitting = None;
            self.end_long_job(LongJob::SplittingColumns, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{
        Consecutive, Delimiter, Engine, EngineError, Qualifier, Split, TextToColumns, Workbook,
        YearlessDates,
    };
    use zenkai_types::{CellPos, Language, Range, SheetId};

    use super::{Settled, run_split, settle};
    use crate::view::text_columns::{SplitOutcome, SplitSlot};

    const IN_2026: YearlessDates = YearlessDates {
        language: Language::English,
        this_year: 2026,
    };

    fn cell(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn book(rows: &[&str]) -> (Workbook, SheetId) {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0).id;
        for (index, text) in rows.iter().enumerate() {
            workbook
                .set_input(sheet, cell(&format!("A{}", index + 1)), text)
                .unwrap();
        }
        (workbook, sheet)
    }

    fn job(source: &str) -> TextToColumns {
        let mut job = TextToColumns::new(Range::parse_a1(source).unwrap(), IN_2026);
        job.destination = cell("B1");
        job.split = Split::Delimited {
            delimiters: vec![Delimiter::Semicolon],
            consecutive: Consecutive::EachSplits,
            qualifier: Qualifier::None,
        };
        job
    }

    #[test]
    fn the_edit_writes_the_pieces_beside_the_source_and_one_undo_takes_them_back() {
        let (mut workbook, sheet) = book(&["a;b", "c;d"]);
        let slot = SplitSlot::new();
        let stop = AtomicBool::new(false);
        run_split(&mut workbook, sheet, &job("A1:A2"), &stop, &slot).unwrap();
        let SplitOutcome::Done(done) = slot.read() else {
            panic!("the split did not finish");
        };
        assert_eq!(done.plan.rows, 2);
        assert_eq!(workbook.input(sheet, cell("B1")), "a");
        assert_eq!(workbook.input(sheet, cell("C2")), "d");
        workbook.undo().unwrap();
        assert_eq!(workbook.input(sheet, cell("B1")), "");
        assert_eq!(workbook.input(sheet, cell("C2")), "");
        assert_eq!(workbook.input(sheet, cell("A1")), "a;b");
    }

    #[test]
    fn a_cancel_raised_before_the_edit_runs_leaves_the_sheet_untouched() {
        let (mut workbook, sheet) = book(&["a;b", "c;d"]);
        let slot = SplitSlot::new();
        let stop = AtomicBool::new(true);
        run_split(&mut workbook, sheet, &job("A1:A2"), &stop, &slot).unwrap();
        assert_eq!(slot.read(), SplitOutcome::Cancelled);
        assert_eq!(workbook.input(sheet, cell("B1")), "");
        assert_eq!(workbook.input(sheet, cell("A1")), "a;b");
    }

    #[test]
    fn a_refusal_fails_the_edit_and_is_recorded_for_the_view() {
        let (mut workbook, sheet) = book(&["a;b", "c;d"]);
        let slot = SplitSlot::new();
        let stop = AtomicBool::new(false);
        let result = run_split(&mut workbook, sheet, &job("A1:B2"), &stop, &slot);
        assert!(matches!(result, Err(EngineError::TextToColumns(_))));
        assert_eq!(slot.read(), SplitOutcome::Failed);
        assert_eq!(workbook.input(sheet, cell("A1")), "a;b");
    }

    #[test]
    fn the_view_waits_for_a_queued_edit_and_forgets_one_that_never_wrote() {
        assert_eq!(settle(SplitOutcome::Waiting, true), None);
        assert_eq!(
            settle(SplitOutcome::Waiting, false),
            Some(Settled::Unchanged)
        );
        assert_eq!(settle(SplitOutcome::Failed, true), Some(Settled::Unchanged));
        assert_eq!(
            settle(SplitOutcome::Cancelled, true),
            Some(Settled::Cancelled)
        );
    }

    #[test]
    fn a_finished_split_settles_with_what_it_wrote() {
        let (mut workbook, sheet) = book(&["a;b"]);
        let slot = SplitSlot::new();
        let stop = AtomicBool::new(false);
        run_split(&mut workbook, sheet, &job("A1:A1"), &stop, &slot).unwrap();
        let Some(Settled::Done(done)) = settle(slot.read(), false) else {
            panic!("the split did not settle as done");
        };
        assert_eq!(done.plan.widest, 2);
    }
}
