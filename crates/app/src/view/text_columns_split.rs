use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui_kit::*;
use zenkai_engine::{EngineError, SplitPlan, TextToColumns};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::remove_duplicates::Origin;
use super::text_columns::{Phase, Session, SplitOutcome, SplitSlot, Splitting};
use super::text_columns_report::result_text;
use super::{Severity, Workspace};
use crate::job_pill::LongJob;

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
        let (job, plan, origin) = match (wizard.job.clone(), wizard.plan) {
            (Some(job), Some(plan)) => (job, plan, wizard.origin),
            _ => return,
        };
        self.start_text_split(job, plan, origin, window, cx);
    }

    pub(super) fn start_text_split(
        &mut self,
        job: TextToColumns,
        plan: SplitPlan,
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
        let queued = self.edit(window, cx, move |workbook| {
            match workbook.text_to_columns(sheet, &job, &stop, &AtomicU32::new(0)) {
                Ok(done) => {
                    filled.fill(SplitOutcome::Done(done));
                    Ok(())
                }
                Err(EngineError::Cancelled) => {
                    filled.fill(SplitOutcome::Cancelled);
                    Ok(())
                }
                Err(error) => {
                    filled.fill(SplitOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            if let Session::Open(wizard) = &mut self.text_columns {
                wizard.phase = Phase::Editing;
            }
            return;
        }
        self.text_columns = Session::Idle;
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
        if matches!(splitting.slot.read(), SplitOutcome::Waiting) && queued {
            return;
        }
        let Some(splitting) = self.text_splitting.take() else {
            return;
        };
        self.end_long_job(LongJob::SplittingColumns, cx);
        match splitting.slot.read() {
            SplitOutcome::Waiting | SplitOutcome::Failed => {
                if let Some(document) = self.documents.get_mut(id) {
                    document.forget_unchanged_edit(splitting.mark);
                }
                self.retitle = true;
            }
            SplitOutcome::Cancelled => {
                if let Some(document) = self.documents.get_mut(id) {
                    document.forget_unchanged_edit(splitting.mark);
                }
                self.retitle = true;
                self.notify(Severity::Info, t!("ttc.cancelled"), cx);
            }
            SplitOutcome::Done(done) => {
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
