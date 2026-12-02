use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, SeriesIn, SeriesPlan, SeriesRequest, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, ValueKind, WorkbookId};

use super::fill_series::{
    Dialog, FilledStats, Planning, RunOutcome, Running, Session, Warning, seed_cells,
};
use super::{Severity, Workspace};
use crate::document::{self, Document};
use crate::fill_series::{
    Axis, FocusTarget, Kind, KindOfSeed, busy_hint, busy_text, cancelled_text, engine_refusal_text,
    field_text, parse_fields, result_columns, result_down, result_right, result_rows, seed_text,
    stop_needed_message, warning_count,
};
use crate::job_pill::SHOW_AFTER;

const TICK: Duration = Duration::from_millis(120);

fn texts_of(dialog: &Dialog, cx: &App) -> (String, String) {
    (
        dialog.step.read(cx).value().to_string(),
        dialog.stop.read(cx).value().to_string(),
    )
}

// The focus goes back to the control that had it when OK was pressed.
fn focused_fill_target(dialog: &Dialog, window: &Window, cx: &App) -> FocusTarget {
    if dialog.axis_focus.is_focused(window) {
        FocusTarget::Axis
    } else if dialog.kind_focus.is_focused(window) {
        FocusTarget::Kind
    } else if dialog.step.focus_handle(cx).is_focused(window) {
        FocusTarget::Step
    } else if dialog.kind == Kind::AutoFill {
        FocusTarget::Kind
    } else {
        FocusTarget::Stop
    }
}

// The seed order matches the engine: empty, formula, error value, text.
fn classify_seed(input: &str, kind: ValueKind, series: Kind) -> Option<KindOfSeed> {
    if input.is_empty() {
        return Some(KindOfSeed::Empty);
    }
    if input.starts_with('=') && series != Kind::AutoFill {
        return Some(KindOfSeed::Formula);
    }
    if kind == ValueKind::Error {
        return Some(KindOfSeed::Error);
    }
    if series != Kind::AutoFill && kind != ValueKind::Number {
        return Some(KindOfSeed::Text);
    }
    None
}

// A single cell without a Stop value names a bad seed before it asks for the
// Stop value. When the rows cannot be read the plan reports the same failure.
fn stop_needed_refusal(
    workbook: &Workbook,
    sheet: SheetId,
    range: Range,
    axis: Axis,
    kind: Kind,
) -> (String, FocusTarget) {
    let bad_seed = workbook
        .skipped_rows(sheet, range)
        .ok()
        .and_then(|skipped| {
            seed_cells(range, axis, &skipped)
                .into_iter()
                .find_map(|pos| {
                    let view = workbook.cell(sheet, pos);
                    classify_seed(&workbook.input(sheet, pos), view.kind, kind)
                        .map(|seed| seed_text(seed, pos, &view.text))
                })
        });
    bad_seed.unwrap_or_else(|| (stop_needed_message(), FocusTarget::Stop))
}

fn shown_step_text(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() { "1" } else { trimmed }
}

impl Workspace {
    fn focus_fill_target(&self, target: FocusTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Entry(dialog) = &self.fill_series else {
            return;
        };
        match target {
            FocusTarget::Axis => window.focus(&dialog.axis_focus, cx),
            FocusTarget::Kind => window.focus(&dialog.kind_focus, cx),
            FocusTarget::Step => {
                dialog.step.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
            }
            FocusTarget::Stop => {
                dialog.stop.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
            }
        }
    }

    fn refuse_fill_entry(
        &mut self,
        message: String,
        target: FocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Entry(dialog) = &mut self.fill_series else {
            return;
        };
        dialog.refused = Some(message);
        dialog.refused_target = Some(target);
        self.focus_fill_target(target, window, cx);
        cx.notify();
    }

    // Validation runs on OK only. First failure wins, in the order
    // Validation.html draws.
    pub(super) fn apply_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Entry(dialog) = &self.fill_series else {
            return;
        };
        let origin = dialog.origin;
        let (axis, kind, unit) = (dialog.axis, dialog.kind, dialog.unit);
        let (step_text, stop_text) = texts_of(dialog, cx);
        let back_to = focused_fill_target(dialog, window, cx);
        let language = zenkai_i18n::active().language();
        let (step, stop) = match parse_fields(&step_text, &stop_text, kind, language) {
            Ok(fields) => fields,
            Err(error) => {
                let (message, target) = field_text(error);
                self.refuse_fill_entry(message, target, window, cx);
                return;
            }
        };
        let range = origin.before.range();
        let extent = match axis {
            Axis::Columns => range.rows(),
            Axis::Rows => u32::from(range.cols()),
        };
        let Some(document) = self
            .documents
            .active()
            .filter(|document| origin.is_current(document))
        else {
            self.fill_series = Session::Idle;
            self.focus_grid(window, cx);
            return;
        };
        let sheet = document.sheet;
        if extent == 1 && stop.is_none() && kind != Kind::AutoFill {
            let Some(workbook) = document.workbook() else {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            };
            let (message, target) = stop_needed_refusal(&workbook, sheet, range, axis, kind);
            drop(workbook);
            self.refuse_fill_entry(message, target, window, cx);
            return;
        }
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let request = SeriesRequest {
            range,
            series_in: axis.engine(),
            kind: kind.engine(unit),
            step,
            stop,
        };
        let Session::Entry(dialog) = std::mem::take(&mut self.fill_series) else {
            return;
        };
        self.fill_series_requests += 1;
        let id = self.fill_series_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop_planning = Arc::clone(&cancel);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.fill_series = Session::Planning(Planning {
            id,
            dialog,
            request,
            cancel,
            focus,
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let planned = cx
                .background_executor()
                .spawn(async move {
                    document::read_shared(&shared).plan_series(sheet, request, &stop_planning)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_fill_plan(id, back_to, planned, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while a series was planned");
            }
        })
        .detach();
    }

    fn finish_fill_plan(
        &mut self,
        id: u64,
        back_to: FocusTarget,
        planned: Result<SeriesPlan, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Planning(planning) = &self.fill_series else {
            return;
        };
        if planning.id != id {
            return;
        }
        let Session::Planning(Planning {
            dialog, request, ..
        }) = std::mem::take(&mut self.fill_series)
        else {
            return;
        };
        let current = self
            .documents
            .active()
            .is_some_and(|document| dialog.origin.is_current(document));
        if !current {
            self.focus_grid(window, cx);
            return;
        }
        match planned {
            Err(EngineError::Series(refusal)) => {
                let (step_text, stop_text) = texts_of(&dialog, cx);
                let (message, target) =
                    engine_refusal_text(&refusal, shown_step_text(&step_text), stop_text.trim());
                self.fill_series = Session::Entry(dialog);
                self.refuse_fill_entry(message, target, window, cx);
            }
            Err(EngineError::Cancelled) => self.focus_grid(window, cx),
            Err(error) => {
                tracing::warn!(%error, "Fill Series could not plan the fill");
                self.notify(Severity::Error, error.to_string(), cx);
                self.focus_grid(window, cx);
            }
            Ok(plan) => match plan.written() {
                Some(written) if plan.occupied() > 0 => {
                    let warning = Warning {
                        count: warning_count(plan.occupied(), written),
                        request,
                        total: plan.cells(),
                        back_to,
                        focus: cx.focus_handle(),
                        cancel_focus: cx.focus_handle().tab_stop(true),
                        replace_focus: cx.focus_handle().tab_stop(true),
                        dialog,
                    };
                    window.focus(&warning.cancel_focus, cx);
                    self.fill_series = Session::Warning(Box::new(warning));
                    cx.notify();
                }
                _ => {
                    self.fill_series = Session::Entry(dialog);
                    self.start_fill_write(request, plan.cells(), window, cx);
                }
            },
        }
    }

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

    pub(super) fn confirm_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.fill_series, Session::Warning(_)) {
            return;
        }
        let Session::Warning(warning) = std::mem::take(&mut self.fill_series) else {
            return;
        };
        let Warning {
            dialog,
            request,
            total,
            ..
        } = *warning;
        self.fill_series = Session::Entry(dialog);
        self.start_fill_write(request, total, window, cx);
    }

    // Cancel, Esc or a second Esc: back to the dialog with every field intact,
    // a second Esc leaves. Nothing was written, so there is no undo step.
    pub(super) fn close_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.fill_series {
            Session::Entry(_) => {
                self.fill_series = Session::Idle;
                self.focus_grid(window, cx);
            }
            Session::Warning(_) => {
                let Session::Warning(warning) = std::mem::take(&mut self.fill_series) else {
                    return;
                };
                let Warning {
                    mut dialog,
                    back_to,
                    ..
                } = *warning;
                dialog.refused = None;
                dialog.refused_target = None;
                self.fill_series = Session::Entry(dialog);
                self.focus_fill_target(back_to, window, cx);
                cx.notify();
            }
            Session::Idle | Session::Planning(_) | Session::Running(_) => {}
        }
    }

    // Esc in the grid, or the palette entry, while a fill plans or runs. The
    // fill is computed off to the side and never starts its write, so there is
    // nothing to roll back and nothing to undo.
    pub(super) fn cancel_fill_series(&mut self, cx: &mut Context<Self>) {
        match &self.fill_series {
            Session::Planning(planning) => planning.cancel.store(true, Ordering::Relaxed),
            Session::Running(running) => running.cancel.store(true, Ordering::Relaxed),
            Session::Idle | Session::Entry(_) | Session::Warning(_) => return,
        }
        cx.notify();
    }

    pub(super) fn pick_fill_axis(
        &mut self,
        axis: Axis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            dialog.axis = axis;
            window.focus(&dialog.axis_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn pick_fill_kind(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            dialog.kind = kind;
            window.focus(&dialog.kind_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn pick_fill_unit(&mut self, unit: Unit, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series
            && dialog.kind == Kind::Date
        {
            dialog.unit = unit;
            cx.notify();
        }
    }

    // Arrow keys move and select together, as in the Paste Special group.
    pub(super) fn toggle_fill_axis(&mut self, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            dialog.axis = match dialog.axis {
                Axis::Rows => Axis::Columns,
                Axis::Columns => Axis::Rows,
            };
            cx.notify();
        }
    }

    pub(super) fn step_fill_kind(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            let order = [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill];
            dialog.kind = stepped(&order, dialog.kind, delta);
            cx.notify();
        }
    }

    pub(super) fn step_fill_unit(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series
            && dialog.kind == Kind::Date
        {
            let order = [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year];
            dialog.unit = stepped(&order, dialog.unit, delta);
            cx.notify();
        }
    }

    pub(super) fn cycle_fill_series_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (focus, stops) = match &self.fill_series {
            Session::Entry(dialog) => (dialog.focus.clone(), fill_stops(dialog)),
            Session::Warning(warning) => (warning.focus.clone(), WARNING_STOPS),
            Session::Idle | Session::Planning(_) | Session::Running(_) => return,
        };
        crate::dialog_focus::cycle(&focus, stops, forward, window, cx);
    }

    pub(super) fn with_fill_series_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(
            cx.listener(|this, _: &FillSeries, window, cx| this.open_fill_series(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &ApplyFillSeries, window, cx| this.apply_fill_series(window, cx)),
        )
        .on_action(cx.listener(|this, _: &ConfirmFillSeries, window, cx| {
            this.confirm_fill_series(window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &CloseFillSeries, window, cx| this.close_fill_series(window, cx)),
        )
        .on_action(cx.listener(|this, _: &CancelFillSeries, _, cx| this.cancel_fill_series(cx)))
        .on_action(cx.listener(|this, _: &FillSeriesAxisPrevious, _, cx| this.toggle_fill_axis(cx)))
        .on_action(cx.listener(|this, _: &FillSeriesAxisNext, _, cx| this.toggle_fill_axis(cx)))
        .on_action(
            cx.listener(|this, _: &FillSeriesKindPrevious, _, cx| this.step_fill_kind(-1, cx)),
        )
        .on_action(cx.listener(|this, _: &FillSeriesKindNext, _, cx| this.step_fill_kind(1, cx)))
        .on_action(
            cx.listener(|this, _: &FillSeriesUnitPrevious, _, cx| this.step_fill_unit(-1, cx)),
        )
        .on_action(cx.listener(|this, _: &FillSeriesUnitNext, _, cx| this.step_fill_unit(1, cx)))
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::ValueKind;

    use super::{classify_seed, shown_step_text};
    use crate::fill_series::{Kind, KindOfSeed};

    #[test]
    fn an_empty_seed_is_refused_for_every_type() {
        for kind in [Kind::Linear, Kind::Date, Kind::AutoFill] {
            let seed = classify_seed("", ValueKind::Empty, kind);
            assert!(matches!(seed, Some(KindOfSeed::Empty)));
        }
    }

    #[test]
    fn only_auto_fill_continues_a_formula() {
        let linear = classify_seed("=A1+1", ValueKind::Number, Kind::Linear);
        assert!(matches!(linear, Some(KindOfSeed::Formula)));
        assert!(classify_seed("=A1+1", ValueKind::Number, Kind::AutoFill).is_none());
    }

    #[test]
    fn an_error_value_is_named_before_text() {
        let seed = classify_seed("#N/A", ValueKind::Error, Kind::Linear);
        assert!(matches!(seed, Some(KindOfSeed::Error)));
    }

    #[test]
    fn text_needs_auto_fill_and_numbers_pass() {
        let text = classify_seed("Item 1", ValueKind::Text, Kind::Growth);
        assert!(matches!(text, Some(KindOfSeed::Text)));
        assert!(classify_seed("Item 1", ValueKind::Text, Kind::AutoFill).is_none());
        assert!(classify_seed("5", ValueKind::Number, Kind::Linear).is_none());
    }

    #[test]
    fn a_blank_step_is_shown_as_one() {
        assert_eq!(shown_step_text("  "), "1");
        assert_eq!(shown_step_text(" 2.5 "), "2.5");
    }
}
