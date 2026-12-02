use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::*;
use zenkai_engine::{EngineError, SeriesPlan, SeriesRefusal, SeriesRequest, Workbook};
use zenkai_i18n::t;
use zenkai_types::SheetId;

use super::fill_series::{Dialog, Planning, Session, Warning};
use super::fill_series_run::Tick;
use super::{Severity, Workspace};
use crate::document;
use crate::fill_series::{FocusTarget, Kind, engine_refusal_text, field_text, parse_fields};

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

// The engine asks for the Stop value of a single cell before it looks at the seed, but the
// dialog names a bad seed first, as Validation.html draws. Planning again with a Stop value
// makes the engine's own seed check answer, so no seed rule is repeated here.
fn plan_naming_a_bad_seed_first(
    workbook: &Workbook,
    sheet: SheetId,
    request: SeriesRequest,
    cancel: &AtomicBool,
) -> Result<SeriesPlan, EngineError> {
    let planned = workbook.plan_series(sheet, request, cancel);
    if !matches!(planned, Err(EngineError::Series(SeriesRefusal::StopNeeded))) {
        return planned;
    }
    let probe = SeriesRequest {
        stop: Some(0.0),
        ..request
    };
    match workbook.plan_series(sheet, probe, cancel) {
        Err(
            seed @ EngineError::Series(
                SeriesRefusal::SeedEmpty(_)
                | SeriesRefusal::SeedError { .. }
                | SeriesRefusal::SeedText(_)
                | SeriesRefusal::SeedFormula(_),
            ),
        ) => Err(seed),
        Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
        _ => planned,
    }
}

fn shown_step_text(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() { "1" } else { trimmed }
}

impl Workspace {
    pub(super) fn focus_fill_target(
        &self,
        target: FocusTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.show_fill_series_after_delay(Tick::Planning(id), cx);
        cx.spawn_in(window, async move |this, cx| {
            let planned = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    plan_naming_a_bad_seed_first(&workbook, sheet, request, &stop_planning)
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
        self.clear_fill_busy(cx);
        let current = self
            .documents
            .active()
            .is_some_and(|document| dialog.origin.is_current(document));
        if !current {
            self.notify(Severity::Warning, t!("series.n_stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        match planned {
            Err(EngineError::Series(refusal)) => {
                let (step_text, stop_text) = texts_of(&dialog, cx);
                let (message, target) = engine_refusal_text(
                    &refusal,
                    dialog.kind,
                    shown_step_text(&step_text),
                    stop_text.trim(),
                );
                self.fill_series = Session::Entry(dialog);
                self.refuse_fill_entry(message, target, window, cx);
            }
            Err(EngineError::Cancelled) => {
                self.notify(Severity::Info, t!("series.n_cancelled"), cx);
                self.focus_grid(window, cx);
            }
            Err(error) => {
                tracing::warn!(%error, "Fill Series could not plan the fill");
                self.notify(Severity::Error, error.to_string(), cx);
                self.focus_grid(window, cx);
            }
            Ok(plan) => match plan.written() {
                Some(written) if plan.occupied() > 0 => {
                    let warning = Warning {
                        count: t!("series.c_count", count = plan.occupied(), range = written),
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
            Session::Idle | Session::Inspecting(_) | Session::Planning(_) | Session::Running(_) => {
            }
        }
    }

    // Esc in the grid, or the palette entry, while a fill plans or runs. The
    // fill is computed off to the side and never starts its write, so there is
    // nothing to roll back and nothing to undo.
    pub(super) fn cancel_fill_series(&mut self, cx: &mut Context<Self>) {
        match &self.fill_series {
            Session::Planning(planning) => planning.cancel.store(true, Ordering::Relaxed),
            Session::Running(running) => running.cancel.store(true, Ordering::Relaxed),
            Session::Idle | Session::Inspecting(_) | Session::Entry(_) | Session::Warning(_) => {
                return;
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::shown_step_text;

    #[test]
    fn a_blank_step_is_shown_as_one() {
        assert_eq!(shown_step_text("  "), "1");
        assert_eq!(shown_step_text(" 2.5 "), "2.5");
    }
}
