use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::*;
use zenkai_engine::{EngineError, SeriesRequest};
use zenkai_i18n::t;
use zenkai_types::{Range, WorkbookId};

use super::fill_series::{FilledStats, RunOutcome, Running, Session};
use super::format_painter::edit_error_text;
use super::{Severity, Workspace};
use crate::document::Document;
use crate::fill_series::{FocusTarget, busy_text, expanded_corner, result_text};
use crate::job_pill::SHOW_AFTER;

const TICK: Duration = Duration::from_millis(120);

pub(super) enum Tick {
    Planning(u64),
    Running {
        progress: Arc<AtomicU64>,
        total: u64,
    },
}

enum Ending {
    Cancelled,
    Unchanged,
    Failed(String),
    Filled(FilledStats),
}

// A fill still queued behind other edits has not run yet, so it keeps waiting.
fn ending_of(outcome: RunOutcome, queued: bool) -> Option<Ending> {
    match outcome {
        RunOutcome::Waiting if queued => None,
        RunOutcome::Waiting | RunOutcome::Cancelled => Some(Ending::Cancelled),
        RunOutcome::Unchanged => Some(Ending::Unchanged),
        RunOutcome::Failed(message) => Some(Ending::Failed(message)),
        RunOutcome::Filled(stats) => Some(Ending::Filled(stats)),
    }
}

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
        let queued = self.edit_on(sheet, window, cx, move |workbook, sheet| {
            let settled = match workbook.fill_series(sheet, request, &stop, &watch) {
                Ok(plan) => match (plan.written(), plan.reach()) {
                    (Some(written), Some(reach)) => RunOutcome::Filled(FilledStats {
                        written,
                        reach,
                        series_in: request.series_in,
                    }),
                    _ => RunOutcome::Unchanged,
                },
                Err(EngineError::Cancelled) => RunOutcome::Cancelled,
                Err(error) => RunOutcome::Failed(edit_error_text(&error)),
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
        self.show_fill_series_after_delay(Tick::Running { progress, total }, cx);
    }

    // A fill that ends within the stock delay never shows its pill.
    pub(super) fn show_fill_series_after_delay(&mut self, tick: Tick, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            loop {
                let shown = this.update(cx, |this, cx| this.tick_fill_series(&tick, cx));
                if !matches!(shown, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
    }

    fn tick_fill_series(&mut self, tick: &Tick, cx: &mut Context<Self>) -> bool {
        let status = match (tick, &self.fill_series) {
            (Tick::Planning(id), Session::Planning(planning)) if planning.id == *id => {
                t!("series.busy_planning").to_string()
            }
            (Tick::Running { progress, total }, Session::Running(_)) => {
                busy_text(progress.load(Ordering::Relaxed).min(*total), *total)
            }
            _ => return false,
        };
        let label: SharedString = format!("{status} {}", t!("series.busy_hint")).into();
        self.fill_series_busy = Some(label.clone());
        self.busy = Some(label);
        cx.notify();
        true
    }

    pub(super) fn clear_fill_busy(&mut self, cx: &mut Context<Self>) {
        if let Some(label) = self.fill_series_busy.take() {
            self.clear_busy(&label, cx);
        }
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
        let Some(ending) = ending_of(outcome, queued) else {
            return;
        };
        let Session::Running(running) = std::mem::take(&mut self.fill_series) else {
            return;
        };
        self.clear_fill_busy(cx);
        self.refocus_grid = true;
        match ending {
            Ending::Cancelled => {
                self.forget_fill_series(&running);
                self.notify(Severity::Info, t!("series.n_cancelled"), cx);
            }
            Ending::Failed(message) => self.notify(Severity::Error, message, cx),
            Ending::Unchanged => self.forget_fill_series(&running),
            Ending::Filled(stats) => self.settle_filled_series(&running, &stats, cx),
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
        self.notify(
            Severity::Info,
            result_text(stats.reach, stats.series_in),
            cx,
        );
    }

    // The selection grows to cover the filled range and the active cell does not move.
    fn expand_fill_selection(&mut self, running: &Running, written: Range, cx: &mut Context<Self>) {
        let before = running.origin.before;
        if self.grid.read(cx).selection() != before {
            return;
        }
        let corner = expanded_corner(before.active, before.range(), written);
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
        self.clear_fill_busy(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{SeriesIn, SeriesReach};
    use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

    use super::{Ending, ending_of};
    use crate::view::fill_series::{FilledStats, RunOutcome};

    fn filled() -> RunOutcome {
        let cell = CellPos::new(RowIdx::clamped(4), ColIdx::clamped(0));
        RunOutcome::Filled(FilledStats {
            written: Range::single(cell),
            reach: SeriesReach {
                lines: 1,
                last: cell,
                stopped: false,
            },
            series_in: SeriesIn::Columns,
        })
    }

    #[test]
    fn a_fill_still_queued_behind_other_edits_keeps_waiting() {
        assert!(ending_of(RunOutcome::Waiting, true).is_none());
    }

    #[test]
    fn a_fill_that_never_ran_ends_as_cancelled() {
        for (outcome, queued) in [
            (RunOutcome::Waiting, false),
            (RunOutcome::Cancelled, false),
            (RunOutcome::Cancelled, true),
        ] {
            assert!(matches!(
                ending_of(outcome, queued),
                Some(Ending::Cancelled)
            ));
        }
    }

    #[test]
    fn a_settled_fill_ends_as_what_the_edit_reported() {
        assert!(matches!(
            ending_of(RunOutcome::Unchanged, true),
            Some(Ending::Unchanged)
        ));
        assert!(matches!(
            ending_of(RunOutcome::Failed("no".into()), false),
            Some(Ending::Failed(message)) if message == "no"
        ));
        assert!(matches!(
            ending_of(filled(), true),
            Some(Ending::Filled(stats)) if stats.reach.lines == 1
        ));
    }
}
