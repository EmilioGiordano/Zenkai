use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::*;
use zenkai_engine::{EngineError, SeriesIn, SeriesRefusal, SeriesRequest};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, ValueKind, WorkbookId};

use crate::job_pill::SHOW_AFTER;

const TICK: Duration = Duration::from_millis(120);
const WARNING_STOPS: usize = 2;

fn fill_stops(dialog: &Dialog) -> usize {
    match dialog.kind {
        Kind::AutoFill => 4,
        Kind::Date => 7,
        Kind::Linear | Kind::Growth => 6,
    }
}

use super::fill_series::{Dialog, Planning, RunOutcome, Running, Session, Warning};
use super::{Severity, Workspace};
use crate::document::{self, Document};
use crate::fill_series::{
    Axis, FocusTarget, Kind, KindOfSeed, Unit, busy_hint, busy_text, cancelled_text,
    engine_refusal_text, field_message, parse_step, parse_stop, result_columns, result_down,
    result_right, result_rows, seed_text, stop_needed_message, unreachable_text, warning_count,
};

fn texts_of(dialog: &Dialog, cx: &mut Context<Workspace>) -> (String, String) {
    (
        dialog.step.read(cx).value().to_string(),
        dialog.stop.read(cx).value().to_string(),
    )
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

fn shown_step_text(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() { "1" } else { trimmed }
}

impl Workspace {
    fn focus_fill_target(
        &self,
        dialog: &Dialog,
        target: FocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        mut dialog: Box<Dialog>,
        message: String,
        target: FocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        dialog.refused = Some(message);
        dialog.refused_target = Some(target);
        self.focus_fill_target(&dialog, target, window, cx);
        self.fill_series = Session::Entry(dialog);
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
        let language = zenkai_i18n::active().language();
        let step = parse_step(&step_text, language);
        let stop = parse_stop(&stop_text, kind, language);
        let back_to = self.fill_series_focused(dialog, window);
        if step.is_none() {
            let message =
                field_message(true, Ok(())).expect("a bad Step value always has a message");
            let dialog = self.take_fill_dialog().expect("Entry was checked");
            self.refuse_fill_entry(dialog, message, FocusTarget::Step, window, cx);
            return;
        }
        if let Err(error) = &stop {
            let message =
                field_message(false, Err(*error)).expect("a bad Stop value always has a message");
            let dialog = self.take_fill_dialog().expect("Entry was checked");
            self.refuse_fill_entry(dialog, message, FocusTarget::Stop, window, cx);
            return;
        }
        let (step, stop) = (step.expect("Step parsed"), stop.expect("Stop parsed"));
        let range = origin.before.range();
        let extent = match axis {
            Axis::Columns => range.rows(),
            Axis::Rows => u32::from(range.cols()),
        };
        let needs_stop = extent == 1 && stop.is_none() && kind != Kind::AutoFill;
        let current = self
            .documents
            .active()
            .filter(|document| origin.is_current(document));
        let Some(document) = current else {
            self.fill_series = Session::Idle;
            self.focus_grid(window, cx);
            return;
        };
        let sheet = document.sheet;
        let Some(workbook) = document.workbook() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        if needs_stop {
            let skipped = workbook.skipped_rows(sheet, range).unwrap_or_default();
            let seeds = super::fill_series::seed_cells(range, axis, &skipped);
            let seed = seeds.into_iter().find_map(|pos| {
                let view = workbook.cell(sheet, pos);
                classify_seed(workbook.input(sheet, pos).as_str(), view.kind, kind)
                    .map(|seed_kind| (pos, seed_kind))
            });
            drop(workbook);
            if let Some((cell, seed_kind)) = seed {
                let (message, target) =
                    seed_text(seed_kind, cell, &self.fill_series_error_text(sheet, cell));
                let dialog = self.take_fill_dialog().expect("Entry was checked");
                self.refuse_fill_entry(dialog, message, target, window, cx);
                return;
            }
            let dialog = self.take_fill_dialog().expect("Entry was checked");
            self.refuse_fill_entry(dialog, stop_needed_message(), FocusTarget::Stop, window, cx);
            return;
        }
        drop(workbook);
        let request = SeriesRequest {
            range,
            series_in: axis.engine(),
            kind: kind.engine(unit),
            step,
            stop,
        };
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let dialog = self.take_fill_dialog().expect("Entry was checked");
        self.fill_series_requests += 1;
        let id_plan = self.fill_series_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let stop_cancel = Arc::clone(&cancel);
        self.fill_series = Session::Planning(Planning {
            id: id_plan,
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
                    document::read_shared(&shared).plan_series(sheet, request, &stop_cancel)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_fill_plan(id_plan, back_to, request, planned, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while a series was planned");
            }
        })
        .detach();
    }

    fn take_fill_dialog(&mut self) -> Option<Box<Dialog>> {
        match std::mem::take(&mut self.fill_series) {
            Session::Entry(dialog) => Some(dialog),
            _ => None,
        }
    }

    fn fill_series_focused(&self, dialog: &Dialog, window: &Window) -> FocusTarget {
        if dialog.axis_focus.is_focused(window) {
            FocusTarget::Axis
        } else if dialog.kind_focus.is_focused(window) {
            FocusTarget::Kind
        } else {
            FocusTarget::Stop
        }
    }

    fn fill_series_error_text(&self, sheet: zenkai_types::SheetId, cell: CellPos) -> String {
        self.documents
            .active()
            .filter(|document| document.sheet == sheet)
            .and_then(Document::workbook)
            .map(|workbook| workbook.cell(sheet, cell).text.clone())
            .unwrap_or_default()
    }

    fn finish_fill_plan(
        &mut self,
        id: u64,
        back_to: FocusTarget,
        request: SeriesRequest,
        planned: Result<zenkai_engine::SeriesPlan, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Planning(planning) = &self.fill_series else {
            return;
        };
        if planning.id != id {
            return;
        }
        let Session::Planning(planning) = std::mem::replace(&mut self.fill_series, Session::Idle)
        else {
            return;
        };
        let current = self
            .documents
            .active()
            .is_some_and(|document| planning.dialog.origin.is_current(document));
        if !current {
            self.focus_grid(window, cx);
            return;
        }
        match planned {
            Err(EngineError::Series(SeriesRefusal::Unreachable)) => {
                let (step_text, stop_text) = texts_of(&planning.dialog, cx);
                let message = unreachable_text(shown_step_text(&step_text), stop_text.trim());
                self.refuse_fill_entry(planning.dialog, message, FocusTarget::Stop, window, cx);
            }
            Err(EngineError::Series(refusal)) => {
                if let Some((message, target)) = engine_refusal_text(&refusal) {
                    self.refuse_fill_entry(planning.dialog, message, target, window, cx);
                } else {
                    self.focus_grid(window, cx);
                }
            }
            Err(EngineError::Cancelled) => self.focus_grid(window, cx),
            Err(error) => {
                tracing::warn!(%error, "Fill Series could not plan the fill");
                self.notify(Severity::Error, error.to_string(), cx);
                self.focus_grid(window, cx);
            }
            Ok(plan) => {
                if plan.occupied() > 0 {
                    let Some(written) = plan.written() else {
                        self.focus_grid(window, cx);
                        return;
                    };
                    let warning = Warning {
                        count: warning_count(plan.occupied(), written),
                        request,
                        total: plan.cells(),
                        back_to,
                        focus: cx.focus_handle(),
                        cancel_focus: cx.focus_handle().tab_stop(true),
                        replace_focus: cx.focus_handle().tab_stop(true),
                        dialog: planning.dialog,
                    };
                    window.focus(&warning.cancel_focus, cx);
                    self.fill_series = Session::Warning(Box::new(warning));
                    cx.notify();
                } else {
                    self.fill_series = Session::Entry(planning.dialog);
                    self.start_fill_write(request, plan.cells(), window, cx);
                }
            }
        }
    }

    // The fill runs in the same background edit as every other write, so
    // Cancel leaves no undo step: the engine computes off to the side and the
    // edit only lands when it ends.
    fn start_fill_write(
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
        let id = origin.document;
        let sheet = origin.sheet;
        let mark = self.documents.get(id).map(|document| document.edit_mark());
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
            let stats = match workbook.fill_series(sheet, request, &stop, &watch) {
                Ok(plan) => {
                    let reach = plan.reach();
                    RunOutcome::Filled(super::fill_series::FilledStats {
                        cells: plan.cells(),
                        written: plan.written(),
                        lines: reach.map(|reach| reach.lines).unwrap_or(0),
                        last: reach.map(|reach| reach.last).unwrap_or(request.range.end),
                        stopped: reach.map(|reach| reach.stopped).unwrap_or(false),
                        columns: request.series_in == SeriesIn::Columns,
                    })
                }
                Err(EngineError::Cancelled) => RunOutcome::Cancelled,
                Err(error) => RunOutcome::Failed(error.to_string()),
            };
            *left.lock().unwrap_or_else(PoisonError::into_inner) = stats;
            Ok(())
        });
        if !queued {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        self.fill_series_requests += 1;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.fill_series = Session::Running(Running {
            id,
            origin,
            request,
            total,
            progress: Arc::clone(&progress),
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
            let tick = this.update(cx, |this, cx| {
                if !this.fill_series_running() {
                    return false;
                }
                this.tick_fill_series(progress, total, cx)
            });
            let Ok(true) = tick else {
                return;
            };
            loop {
                cx.background_executor().timer(TICK).await;
                let tick = this.update(cx, |this, cx| {
                    if !this.fill_series_running() {
                        return false;
                    }
                    this.tick_fill_series(progress, total, cx)
                });
                if !matches!(tick, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn tick_fill_series(
        &mut self,
        progress: Arc<AtomicU64>,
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
        match outcome {
            RunOutcome::Waiting | RunOutcome::Cancelled => {
                self.forget_fill_series(&running, cx);
                self.notify(Severity::Info, cancelled_text(), cx);
                self.refocus_grid = true;
            }
            RunOutcome::Failed(message) => {
                self.notify(Severity::Error, message, cx);
                self.refocus_grid = true;
            }
            RunOutcome::Filled(stats) => self.settle_filled_series(running, stats, cx),
        }
        cx.notify();
    }

    fn settle_filled_series(
        &mut self,
        running: Running,
        stats: super::fill_series::FilledStats,
        cx: &mut Context<Self>,
    ) {
        let id = running.id;
        let Some(written) = stats.written else {
            self.forget_fill_series(&running, cx);
            self.refocus_grid = true;
            return;
        };
        if self.documents.active_id() == Some(id) {
            self.expand_fill_selection(&running, written, cx);
        }
        let text = if stats.lines > 1 {
            if stats.columns {
                result_columns(stats.lines, u32::from(stats.last.row.get()) + 1)
            } else {
                result_rows(stats.lines, stats.last.col.letters())
            }
        } else if stats.columns {
            result_down(u32::from(stats.last.row.get()) + 1, stats.stopped)
        } else {
            result_right(stats.last.col.letters(), stats.stopped)
        };
        self.notify(Severity::Info, text, cx);
        self.refocus_grid = true;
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

    fn forget_fill_series(&mut self, running: &Running, cx: &mut Context<Self>) {
        if let Some(document) = self.documents.get_mut(running.id)
            && document.forget_unchanged_edit(running.mark)
        {
            self.retitle = true;
        }
        let _ = cx;
    }

    // The document the fill ran in is gone, or a newer one took its place.
    pub(super) fn abandon_fill_series(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let ours = match &self.fill_series {
            Session::Planning(planning) => planning.dialog.origin.document == id,
            Session::Running(running) => running.id == id,
            Session::Entry(_) | Session::Warning(_) => false,
            Session::Idle => false,
        };
        if ours {
            if let Session::Planning(planning) = &self.fill_series {
                planning.cancel.store(true, Ordering::Relaxed);
            }
            if let Session::Running(running) = &self.fill_series {
                running.cancel.store(true, Ordering::Relaxed);
            }
            self.fill_series = Session::Idle;
            self.busy = None;
            cx.notify();
        }
    }

    pub(super) fn confirm_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Warning(_) = &self.fill_series else {
            return;
        };
        let Session::Warning(warning) = std::mem::replace(&mut self.fill_series, Session::Idle)
        else {
            return;
        };
        self.fill_series = Session::Entry(warning.dialog);
        self.start_fill_write(warning.request, warning.total, window, cx);
    }

    // Cancel, Esc or a second Esc: back to the dialog with every field intact,
    // a second Esc leaves. Nothing was written, so there is no undo step.
    pub(super) fn close_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.fill_series, Session::Running(_) | Session::Idle) {
            return;
        }
        match std::mem::take(&mut self.fill_series) {
            Session::Entry(_) => {
                self.focus_grid(window, cx);
            }
            Session::Warning(warning) => {
                let back_to = warning.back_to;
                let mut dialog = warning.dialog;
                dialog.refused = None;
                dialog.refused_target = None;
                self.focus_fill_target(&dialog, back_to, window, cx);
                self.fill_series = Session::Entry(dialog);
                cx.notify();
            }
            Session::Planning(planning) => {
                planning.cancel.store(true, Ordering::Relaxed);
                self.focus_grid(window, cx);
            }
            Session::Running(_) | Session::Idle => {}
        }
    }

    // Esc in the grid, or the palette entry, while the strip shows. The fill
    // is computed off to the side and never starts its write, so there is
    // nothing to roll back and nothing to undo.
    pub(super) fn cancel_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Session::Running(running) = &self.fill_series {
            running.cancel.store(true, Ordering::Relaxed);
            window.focus(&running.focus, cx);
            cx.notify();
        }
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

    pub(super) fn pick_fill_unit(
        &mut self,
        unit: Unit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            if dialog.kind == Kind::Date {
                dialog.unit = unit;
                cx.notify();
            }
        }
    }

    // Arrow keys move and select together, as in the Paste Special group.
    pub(super) fn step_fill_axis(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            if delta != 0 {
                dialog.axis = match dialog.axis {
                    Axis::Rows => Axis::Columns,
                    Axis::Columns => Axis::Rows,
                };
            }
            cx.notify();
        }
    }

    pub(super) fn step_fill_kind(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            let order = [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill];
            let at = order
                .iter()
                .position(|kind| *kind == dialog.kind)
                .unwrap_or(0);
            let next = at
                .saturating_add_signed(isize::from(delta))
                .min(order.len() - 1);
            dialog.kind = order[next];
            cx.notify();
        }
    }

    pub(super) fn step_fill_unit(&mut self, delta: i8, cx: &mut Context<Self>) {
        if let Session::Entry(dialog) = &mut self.fill_series {
            if dialog.kind != Kind::Date {
                return;
            }
            let order = [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year];
            let at = order
                .iter()
                .position(|unit| *unit == dialog.unit)
                .unwrap_or(0);
            let next = at
                .saturating_add_signed(isize::from(delta))
                .min(order.len() - 1);
            dialog.unit = order[next];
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
        use crate::actions::{
            ApplyFillSeries, CancelFillSeries, CloseFillSeries, ConfirmFillSeries, FillSeries,
            FillSeriesAxisNext, FillSeriesAxisPrevious, FillSeriesKindNext, FillSeriesKindPrevious,
            FillSeriesUnitNext, FillSeriesUnitPrevious,
        };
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
        .on_action(
            cx.listener(|this, _: &CancelFillSeries, window, cx| {
                this.cancel_fill_series(window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &FillSeriesAxisPrevious, _, cx| this.step_fill_axis(-1, cx)),
        )
        .on_action(cx.listener(|this, _: &FillSeriesAxisNext, _, cx| this.step_fill_axis(1, cx)))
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
