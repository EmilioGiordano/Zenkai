use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::RuleAdded;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::condfmt::{CondFmt, Dialog, MarkUnchanged, union_ranges};
use super::{Severity, Workspace};
use crate::condfmt::build_rule;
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
    pub(super) cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl MarkUnchanged for Adding {
    fn mark_unchanged(&self, id: WorkbookId, workspace: &mut Workspace) -> bool {
        self.mark.mark_unchanged(id, workspace)
    }
}

impl Workspace {
    pub(super) fn start_condfmt_add(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        first: String,
        second: String,
    ) {
        let CondFmt::Dialog(dialog) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        let current = self
            .documents
            .active()
            .is_some_and(|document| self.current_dialog_taken(&dialog, document));
        if !current {
            self.focus_grid(window, cx);
            self.notify(Severity::Warning, t!("condfmt.stale"), cx);
            return;
        }
        let rule = build_rule(dialog.kind, &first, &second, dialog.unique);
        let preset = dialog.preset;
        let sheet = dialog.origin.sheet;
        let selection = dialog.selection.clone();
        let slot = AddSlot::new();
        let left_by_edit = slot.clone();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let Some(mark_document) = self.documents.active() else {
            return;
        };
        let mark = mark_document.edit_mark();
        let document_id = mark_document.id;
        self.forget_review_range(
            sheet,
            selection
                .iter()
                .copied()
                .reduce(union_ranges)
                .unwrap_or(selection[0]),
            cx,
        );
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

    fn current_dialog_taken(&self, dialog: &Dialog, document: &crate::document::Document) -> bool {
        document.id == dialog.origin.document
            && document.sheet == dialog.origin.sheet
            && document.generation() == dialog.origin.generation()
            && document.edit_count() == dialog.origin.edits()
    }

    pub(super) fn finish_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let adding = match &self.condfmt {
            CondFmt::Adding(adding) if adding.document == id => adding.slot.read(),
            CondFmt::Dialog(_) => {
                self.refresh_condfmt_preview(cx);
                return;
            }
            _ => return,
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        if adding == AddOutcome::Waiting && queued {
            return;
        }
        let Some(adding) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        let CondFmt::Adding(adding) = adding else {
            return;
        };
        self.end_long_job(LongJob::CondFmt, cx);
        let cancelled = adding.cancel.load(Ordering::Relaxed);
        match adding.slot.read() {
            AddOutcome::Added(RuleAdded::Added) => {
                if cancelled {
                    self.undo_condfmt_add(id, cx);
                    self.notify(Severity::Info, t!("condfmt.cancelled"), cx);
                } else if adding.mark_unchanged(id, self) {
                    self.retitle = true;
                }
            }
            AddOutcome::Added(RuleAdded::AlreadyThere) => {
                if cancelled {
                    self.notify(Severity::Info, t!("condfmt.cancelled"), cx);
                } else {
                    self.notify(Severity::Info, t!("condfmt.already_there"), cx);
                }
                if adding.mark_unchanged(id, self) {
                    self.retitle = true;
                }
            }
            AddOutcome::Cancelled => {
                if adding.mark_unchanged(id, self) {
                    self.retitle = true;
                }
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
            .is_err()
        {
            return;
        }
        self.flush_edits(id, cx);
    }

    pub(super) fn abandon_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if matches!(&self.condfmt, CondFmt::Adding(adding) if adding.document == id) {
            self.condfmt = CondFmt::Idle;
            self.end_long_job(LongJob::CondFmt, cx);
        }
    }
}
