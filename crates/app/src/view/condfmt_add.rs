use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{Engine, HighlightRule, RuleAdded};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::condfmt::{CondFmt, union_ranges};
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
        let queued = self.edit(window, cx, move |workbook| {
            if stop.load(Ordering::Relaxed) {
                left_by_edit.fill(AddOutcome::Cancelled);
                return Ok(());
            }
            match workbook.add_highlight_rule(sheet, &selection, &rule, preset) {
                Ok(added) => {
                    left_by_edit.fill(AddOutcome::Added(added));
                    Ok(())
                }
                Err(error) => {
                    left_by_edit.fill(AddOutcome::Failed);
                    Err(error)
                }
            }
        });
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
