use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, HighlightRule, Preset, RuleAdded, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::condfmt::CondFmt;
use super::{Severity, Workspace};
use crate::document::{Document, EditMark};
use crate::job_pill::LongJob;

#[derive(Clone)]
pub(super) struct AddSlot(Arc<Mutex<AddOutcome>>);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum AddOutcome {
    Waiting,
    Added(RuleAdded),
    Cancelled,
    Failed,
}

impl AddSlot {
    pub(super) fn new() -> AddSlot {
        AddSlot(Arc::new(Mutex::new(AddOutcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: AddOutcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> AddOutcome {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Adding {
    pub(super) document: WorkbookId,
    pub(super) slot: AddSlot,
    pub(super) mark: EditMark,
    pub(super) cancel: Arc<AtomicBool>,
}

// What the add queues on the document: it runs on the worker and leaves its outcome in the
// slot for `finish_condfmt`, so a cancel before it runs writes nothing.
fn add_rule_edit(
    slot: AddSlot,
    stop: Arc<AtomicBool>,
    sheet: SheetId,
    selection: [Range; 1],
    rule: HighlightRule,
    preset: Preset,
) -> impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static {
    move |workbook| {
        if stop.load(Ordering::Relaxed) {
            slot.fill(AddOutcome::Cancelled);
            return Ok(());
        }
        match workbook.add_highlight_rule(sheet, &selection, &rule, preset) {
            Ok(added) => {
                slot.fill(AddOutcome::Added(added));
                Ok(())
            }
            Err(error) => {
                slot.fill(AddOutcome::Failed);
                Err(error)
            }
        }
    }
}

impl Workspace {
    pub(super) fn start_condfmt_add(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        rule: HighlightRule,
    ) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let (preset, sheet, selection) = (dialog.preset, dialog.origin.sheet, dialog.selection);
        let (document_id, mark) = (document.id, document.edit_mark());
        let slot = AddSlot::new();
        let left_by_edit = slot.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        self.forget_review_range(sheet, selection[0], cx);
        let queued = self.edit(
            window,
            cx,
            add_rule_edit(left_by_edit, stop, sheet, selection, rule, preset),
        );
        if !queued {
            return;
        }
        self.condfmt = CondFmt::Adding(Box::new(Adding {
            document: document_id,
            slot,
            mark,
            cancel,
        }));
        self.start_long_job(LongJob::CondFmt, cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn finish_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if matches!(self.condfmt, CondFmt::Dialog(_)) {
            self.refresh_condfmt_preview(cx);
            return;
        }
        let outcome = match &self.condfmt {
            CondFmt::Adding(adding) if adding.document == id => adding.slot.read(),
            _ => return,
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        if outcome == AddOutcome::Waiting && queued {
            return;
        }
        let CondFmt::Adding(adding) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        self.end_long_job(LongJob::CondFmt, cx);
        let cancelled = adding.cancel.load(Ordering::Relaxed);
        match outcome {
            AddOutcome::Added(RuleAdded::Added) => {
                if cancelled {
                    self.undo_condfmt_add(id, cx);
                    self.notify(Severity::Info, t!("condfmt.cancelled"), cx);
                }
            }
            AddOutcome::Added(RuleAdded::AlreadyThere) => {
                let notice = if cancelled {
                    t!("condfmt.cancelled")
                } else {
                    t!("condfmt.already_there")
                };
                self.notify(Severity::Info, notice, cx);
                self.forget_unchanged_condfmt(id, adding.mark);
            }
            AddOutcome::Cancelled => {
                self.forget_unchanged_condfmt(id, adding.mark);
                self.notify(Severity::Info, t!("condfmt.cancelled"), cx);
            }
            AddOutcome::Failed | AddOutcome::Waiting => {}
        }
    }

    fn undo_condfmt_add(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        if document
            .queue_user_edit(Box::new(|workbook| workbook.undo()))
            .is_ok()
        {
            self.flush_edits(id, cx);
        }
    }

    pub(super) fn abandon_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if matches!(&self.condfmt, CondFmt::Adding(adding) if adding.document == id) {
            self.condfmt = CondFmt::Idle;
            self.end_long_job(LongJob::CondFmt, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use zenkai_engine::{Engine, HighlightRule, Preset, RuleAdded, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{AddOutcome, AddSlot, add_rule_edit};

    const SHEET: SheetId = SheetId(0);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn column(values: &[&str]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book
    }

    fn highlighted(book: &Workbook, a1: &str) -> bool {
        book.shown_style(SHEET, pos(a1)).unwrap().fill.is_some()
    }

    fn run(book: &mut Workbook, stop: &Arc<AtomicBool>, value: &str) -> (AddOutcome, bool) {
        let slot = AddSlot::new();
        let edit = add_rule_edit(
            slot.clone(),
            Arc::clone(stop),
            SHEET,
            [Range::parse_a1("A1:A2").unwrap()],
            HighlightRule::GreaterThan(value.to_string()),
            Preset::LightRedFill,
        );
        let queued = edit(book);
        (slot.read(), queued.is_ok())
    }

    #[test]
    fn the_queued_add_writes_the_rule_once_and_one_undo_removes_it() {
        let mut book = column(&["1", "20"]);
        let stop = Arc::new(AtomicBool::new(false));
        assert_eq!(
            run(&mut book, &stop, "10"),
            (AddOutcome::Added(RuleAdded::Added), true)
        );
        assert!(highlighted(&book, "A2") && !highlighted(&book, "A1"));
        assert_eq!(
            run(&mut book, &stop, "10"),
            (AddOutcome::Added(RuleAdded::AlreadyThere), true)
        );
        book.undo().unwrap();
        assert!(!highlighted(&book, "A2"));
    }

    #[test]
    fn a_cancel_before_the_queued_add_runs_writes_nothing() {
        let mut book = column(&["1", "20"]);
        let stop = Arc::new(AtomicBool::new(false));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(run(&mut book, &stop, "10"), (AddOutcome::Cancelled, true));
        assert!(!highlighted(&book, "A2"));
    }

    #[test]
    fn a_rule_the_engine_refuses_fails_the_edit_and_writes_nothing() {
        let mut book = column(&["1", "20"]);
        let stop = Arc::new(AtomicBool::new(false));
        assert_eq!(run(&mut book, &stop, ""), (AddOutcome::Failed, false));
        assert!(!highlighted(&book, "A2"));
    }
}
