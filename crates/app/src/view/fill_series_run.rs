use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::*;
use zenkai_engine::{EngineError, SeriesIn, SeriesRequest};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, WorkbookId};

use super::fill_series::{FilledStats, RunOutcome, Running, Session};
use super::{Severity, Workspace};
use crate::document::Document;
use crate::fill_series::{
    FocusTarget, busy_hint, busy_text, cancelled_text, result_columns, result_down, result_right,
    result_rows,
};
use crate::job_pill::SHOW_AFTER;

const TICK: Duration = Duration::from_millis(120);

impl Workspace {
    // The fill runs in the same background edit as every other write, so
    // Cancel leaves no undo step: the engine computes off to the side and the
    // edit only lands when it ends.
    pub(super) fn start_fill_write(
        &mut self,
        request: SeriesRequest,
        total: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Entry(dialog) = &self.fill_series else {
            return;
        };
        let origin = dialog.origin;
        let sheet = origin.sheet;
        let mark = self
            .documents
            .active()
            .filter(|document| origin.is_current(document))
            .map(Document::edit_mark);
        let Some(mark) = mark else {
            self.fill_series = Session::Idle;
            self.focus_grid(window, cx);
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU64::new(0));
        let outcome = Arc::new(Mutex::new(RunOutcome::Waiting));
        let left = Arc::clone(&outcome);
        let stop = Arc::clone(&cancel);
        let watch = Arc::clone(&progress);
        let queued = self.edit(window, cx, move |workbook| {
            let settled = match workbook.fill_series(sheet, request, &stop, &watch) {
                Ok(plan) => match (plan.written(), plan.reach()) {
                    (Some(written), Some(reach)) => RunOutcome::Filled(FilledStats {
                        written,
                        reach,
                        columns: request.series_in == SeriesIn::Columns,
                    }),
                    _ => RunOutcome::Unchanged,
                },
                Err(EngineError::Cancelled) => RunOutcome::Cancelled,
                Err(error) => RunOutcome::Failed(error.to_string()),
            };
            *left.lock().unwrap_or_else(PoisonError::into_inner) = settled;
            Ok(())
        });
        if !queued {
            self.focus_fill_target(FocusTarget::Axis, window, cx);
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.fill_series = Session::Running(Running {
            id: origin.document,
            origin,
            cancel,
            outcome,
            mark,
            focus,
        });
        cx.notify();
        self.show_fill_series_after_delay(progress, total, cx);
    }

    // A fill that ends within the stock delay never shows its pill.
    fn show_fill_series_after_delay(
        &mut self,
        progress: Arc<AtomicU64>,
        total: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let tick = this.update(cx, |this, cx| this.tick_fill_series(&progress, total, cx));
            if !matches!(tick, Ok(true)) {
                return;
            }
            loop {
                cx.background_executor().timer(TICK).await;
                let tick = this.update(cx, |this, cx| this.tick_fill_series(&progress, total, cx));
                if !matches!(tick, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn tick_fill_series(
        &mut self,
        progress: &AtomicU64,
        total: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.fill_series_running() {
            return false;
        }
        let done = progress.load(Ordering::Relaxed).min(total);
        self.busy = Some(format!("{} {}", busy_text(done, total), busy_hint()).into());
        cx.notify();
        true
    }

    // Called when a batch of `id` ends: the fill reports once its own batch has.
    pub(super) fn finish_fill_series(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Session::Running(running) = &self.fill_series else {
            return;
        };
        if running.id != id {
            return;
        }
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let outcome = running
            .outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if matches!(outcome, RunOutcome::Waiting) && queued {
            return;
        }
        let Session::Running(running) = std::mem::take(&mut self.fill_series) else {
            return;
        };
        self.busy = None;
        self.refocus_grid = true;
        match outcome {
            RunOutcome::Waiting | RunOutcome::Cancelled => {
                self.forget_fill_series(&running);
                self.notify(Severity::Info, cancelled_text(), cx);
            }
            RunOutcome::Failed(message) => self.notify(Severity::Error, message, cx),
            RunOutcome::Unchanged => self.forget_fill_series(&running),
            RunOutcome::Filled(stats) => self.settle_filled_series(&running, &stats, cx),
        }
        cx.notify();
    }

    fn settle_filled_series(
        &mut self,
        running: &Running,
        stats: &FilledStats,
        cx: &mut Context<Self>,
    ) {
        if self.documents.active_id() == Some(running.id) {
            self.expand_fill_selection(running, stats.written, cx);
        }
        let reach = stats.reach;
        let text = match (reach.lines > 1, stats.columns) {
            (true, true) => result_columns(reach.lines, reach.last.row.get() + 1),
            (true, false) => result_rows(reach.lines, reach.last.col.letters()),
            (false, true) => result_down(reach.last.row.get() + 1, reach.stopped),
            (false, false) => result_right(reach.last.col.letters(), reach.stopped),
        };
        self.notify(Severity::Info, text, cx);
    }

    // The selection becomes the union of the old selection and the filled
    // range; the active cell does not move.
    fn expand_fill_selection(&mut self, running: &Running, written: Range, cx: &mut Context<Self>) {
        let before = running.origin.before;
        if self.grid.read(cx).selection() != before {
            return;
        }
        let start = CellPos::new(
            before.range().start.row.min(written.start.row),
            before.range().start.col.min(written.start.col),
        );
        let end = CellPos::new(
            before.range().end.row.max(written.end.row),
            before.range().end.col.max(written.end.col),
        );
        let corner = if before.active == start { end } else { start };
        self.grid.update(cx, |grid, cx| {
            grid.select_in_place(before.active, corner, cx)
        });
    }

    fn forget_fill_series(&mut self, running: &Running) {
        if let Some(document) = self.documents.get_mut(running.id)
            && document.forget_unchanged_edit(running.mark)
        {
            self.retitle = true;
        }
    }

    // The document the fill ran in is gone, or a newer one took its place.
    pub(super) fn abandon_fill_series(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        match &self.fill_series {
            Session::Planning(planning) if planning.dialog.origin.document == id => {
                planning.cancel.store(true, Ordering::Relaxed);
            }
            Session::Running(running) if running.id == id => {
                running.cancel.store(true, Ordering::Relaxed);
            }
            _ => return,
        }
        self.fill_series = Session::Idle;
        self.busy = None;
        cx.notify();
    }
}
