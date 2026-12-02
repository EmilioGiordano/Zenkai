use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::ClearedRules;
use zenkai_i18n::t;
use zenkai_types::{Range, WorkbookId};

use super::condfmt::{CondFmt, MarkUnchanged};
use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document::{Document, EditMark};
use crate::job_pill::LongJob;

pub(super) struct Alert {
    pub(super) origin: Origin,
    pub(super) selection: Vec<Range>,
    pub(super) outlook: ClearedRules,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
}

#[derive(Clone)]
pub(super) struct ClearSlot(Arc<Mutex<ClearOutcome>>);

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum ClearOutcome {
    Waiting,
    Cleared(ClearedRules),
    Cancelled,
    Failed,
}

impl ClearSlot {
    pub(super) fn new() -> ClearSlot {
        ClearSlot(Arc::new(Mutex::new(ClearOutcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: ClearOutcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> ClearOutcome {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

pub(super) struct Clearing {
    pub(super) document: WorkbookId,
    pub(super) slot: ClearSlot,
    pub(super) mark: EditMark,
    pub(super) cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl MarkUnchanged for Clearing {
    fn mark_unchanged(&self, id: WorkbookId, workspace: &mut Workspace) -> bool {
        self.mark.mark_unchanged(id, workspace)
    }
}

impl Workspace {
    pub(super) fn open_clear_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Dialog(_) | CondFmt::Alert(_) => return,
            CondFmt::Adding(_) | CondFmt::Clearing(_) => {
                self.notify(Severity::Info, t!("condfmt.ignored_while_busy"), cx);
                return;
            }
            CondFmt::Idle => {}
        }
        if !self.condfmt_guard(cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if document.workbook().is_none() || document.has_pending() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let selection = self.grid.read(cx).selection();
        let ranges = vec![selection.range()];
        let sheet = document.sheet;
        let outlook = match document
            .workbook()
            .and_then(|book| book.clear_rules_outlook(sheet, &ranges).ok())
        {
            Some(outlook) => outlook,
            None => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            }
        };
        if outlook.removed == 0 && outlook.trimmed == 0 {
            self.notify(
                Severity::Info,
                t!("condfmt.nothing_to_clear", range = ranges[0].to_string()),
                cx,
            );
            return;
        }
        if outlook.others.is_empty() {
            self.start_clear_condfmt(ranges, window, cx);
            return;
        }
        let origin = Origin::of(document, selection);
        self.condfmt = CondFmt::Alert(Box::new(Alert {
            origin,
            selection: ranges,
            outlook,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
        }));
        if let CondFmt::Alert(alert) = &self.condfmt {
            window.focus(&alert.cancel_focus, cx);
        }
        cx.notify();
    }

    fn start_clear_condfmt(
        &mut self,
        selection: Vec<Range>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mark_document) = self.documents.active() else {
            return;
        };
        let mark = mark_document.edit_mark();
        let document_id = mark_document.id;
        let sheet = mark_document.sheet;
        let slot = ClearSlot::new();
        let left_by_edit = slot.clone();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let queued = self.edit(window, cx, move |workbook| {
            if stop.load(Ordering::Relaxed) {
                left_by_edit.fill(ClearOutcome::Cancelled);
                return Ok(());
            }
            match workbook.clear_rules(sheet, &selection) {
                Ok(cleared) => {
                    left_by_edit.fill(ClearOutcome::Cleared(cleared));
                    Ok(())
                }
                Err(error) => {
                    left_by_edit.fill(ClearOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            return;
        }
        self.condfmt = CondFmt::Clearing(Box::new(Clearing {
            document: document_id,
            slot,
            mark,
            cancel,
        }));
        self.start_long_job(LongJob::CondFmt, cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn confirm_clear_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Alert(alert) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        self.start_clear_condfmt(alert.selection.clone(), window, cx);
    }

    pub(super) fn finish_clear_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let clearing = match &self.condfmt {
            CondFmt::Clearing(clearing) if clearing.document == id => clearing.slot.read(),
            _ => return,
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        if clearing == ClearOutcome::Waiting && queued {
            return;
        }
        let Some(clearing) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        let CondFmt::Clearing(clearing) = clearing else {
            return;
        };
        self.end_long_job(LongJob::CondFmt, cx);
        let cancelled = clearing.cancel.load(Ordering::Relaxed);
        match clearing.slot.read() {
            ClearOutcome::Cleared(outlook) => {
                if cancelled {
                    self.notify(Severity::Info, t!("condfmt.cancelled"), cx);
                } else {
                    let removed = t!("condfmt.clear_removed", count = outlook.removed);
                    let trimmed = t!("condfmt.clear_trimmed", count = outlook.trimmed);
                    self.notify(
                        Severity::Info,
                        t!("condfmt.cleared", removed = removed, trimmed = trimmed),
                        cx,
                    );
                }
                if clearing.mark_unchanged(id, self) {
                    self.retitle = true;
                }
            }
            ClearOutcome::Cancelled => {
                if clearing.mark_unchanged(id, self) {
                    self.retitle = true;
                }
                self.notify(Severity::Info, t!("condfmt.cancelled"), cx);
            }
            ClearOutcome::Failed | ClearOutcome::Waiting => {}
        }
    }

    pub(super) fn abandon_clear_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if matches!(&self.condfmt, CondFmt::Clearing(clearing) if clearing.document == id) {
            self.condfmt = CondFmt::Idle;
            self.end_long_job(LongJob::CondFmt, cx);
        }
    }
}
