use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{
    Engine, EngineError, SeriesIn, SeriesReach, SeriesRefusal, SeriesRequest, is_date_format,
};
use zenkai_i18n::t;
use zenkai_types::{CellView, Range, ValueKind, WorkbookId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document;
use crate::fill_series::{Axis, FocusTarget, Kind, Unit};

#[derive(Clone, Debug)]
pub(super) struct FilledStats {
    pub(super) written: Range,
    pub(super) reach: SeriesReach,
    pub(super) series_in: SeriesIn,
}

#[derive(Clone, Debug)]
pub(super) enum RunOutcome {
    Waiting,
    Cancelled,
    Failed(String),
    Unchanged,
    Filled(FilledStats),
}

struct Inspected {
    blocker: Result<Option<SeriesRefusal>, EngineError>,
    first: CellView,
}

pub(super) struct Dialog {
    pub(super) origin: Origin,
    pub(super) axis: Axis,
    pub(super) kind: Kind,
    pub(super) unit: Unit,
    pub(super) step: Entity<InputState>,
    pub(super) stop: Entity<InputState>,
    pub(super) refused: Option<String>,
    pub(super) refused_target: Option<FocusTarget>,
    pub(super) focus: FocusHandle,
    pub(super) axis_focus: FocusHandle,
    pub(super) kind_focus: FocusHandle,
    pub(super) unit_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    _typing: [Subscription; 2],
}

pub(super) struct Warning {
    pub(super) dialog: Box<Dialog>,
    pub(super) request: SeriesRequest,
    pub(super) total: u64,
    pub(super) count: String,
    pub(super) back_to: FocusTarget,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) replace_focus: FocusHandle,
}

pub(super) struct Planning {
    pub(super) id: u64,
    pub(super) dialog: Box<Dialog>,
    pub(super) request: SeriesRequest,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) focus: FocusHandle,
}

pub(super) struct Running {
    pub(super) id: WorkbookId,
    pub(super) origin: Origin,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) outcome: Arc<Mutex<RunOutcome>>,
    pub(super) mark: crate::document::EditMark,
    pub(super) focus: FocusHandle,
}

#[derive(Default)]
pub(super) enum Session {
    #[default]
    Idle,
    Inspecting(u64),
    Entry(Box<Dialog>),
    Warning(Box<Warning>),
    Planning(Planning),
    Running(Running),
}

fn field_state(
    initial: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial))
}

impl Workspace {
    pub(super) fn fill_series_running(&self) -> bool {
        matches!(self.fill_series, Session::Planning(_) | Session::Running(_))
    }

    pub(super) fn fill_series_is_open(&self) -> bool {
        !matches!(self.fill_series, Session::Idle)
    }

    // While a series plans or writes the grid takes no edits and drops keystrokes, so none is
    // replayed and a cancelled fill leaves the document exactly as it was.
    pub(super) fn fill_series_blocks_editing(&self) -> bool {
        let document = match &self.fill_series {
            Session::Planning(planning) => planning.dialog.origin.document,
            Session::Running(running) => running.id,
            _ => return false,
        };
        Some(document) == self.documents.active_id()
    }

    pub(super) fn open_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.fill_series {
            Session::Entry(dialog) => {
                window.focus(&dialog.axis_focus, cx);
                return;
            }
            Session::Warning(warning) => {
                window.focus(&warning.cancel_focus, cx);
                return;
            }
            Session::Planning(_) | Session::Running(_) => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            }
            Session::Inspecting(_) => return,
            Session::Idle => {}
        }
        if self.fill_run.is_some()
            || self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.move_copy.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.condfmt_sheet_locked()
            || self.text_columns_open()
            || self.user_is_editing(cx)
        {
            return;
        }
        if self.refuse_several_areas(cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let selection = self.grid.read(cx).selection();
        let origin = Origin::of(document, selection);
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let (sheet, range) = (origin.sheet, origin.before.range());
        self.fill_series_requests += 1;
        let id = self.fill_series_requests;
        self.fill_series = Session::Inspecting(id);
        cx.spawn_in(window, async move |this, cx| {
            let inspected = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    Inspected {
                        blocker: workbook.fill_blocker(sheet, range),
                        first: workbook.cell(sheet, range.start),
                    }
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_fill_inspection(id, origin, inspected, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while a series was inspected");
            }
        })
        .detach();
    }

    fn finish_fill_inspection(
        &mut self,
        id: u64,
        origin: Origin,
        inspected: Inspected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.fill_series, Session::Inspecting(open) if open == id) {
            return;
        }
        self.fill_series = Session::Idle;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if !current {
            self.notify(Severity::Warning, t!("series.n_stale"), cx);
            return;
        }
        match inspected.blocker {
            Ok(None) => {}
            Ok(Some(SeriesRefusal::Merged(hit))) => {
                self.notify(Severity::Warning, t!("series.n_merged", range = hit), cx);
                return;
            }
            Ok(Some(SeriesRefusal::Array(hit))) => {
                self.notify(Severity::Warning, t!("series.n_array", range = hit), cx);
                return;
            }
            Ok(Some(other)) => {
                self.notify(Severity::Warning, other.to_string(), cx);
                return;
            }
            Err(error) => {
                tracing::warn!(%error, "Fill Series could not inspect the selection");
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
        }
        let first = inspected.first;
        let range = origin.before.range();
        let axis = Axis::of(range);
        let kind = if first.kind == ValueKind::Number
            && first.number.is_some()
            && is_date_format(&first.style.num_fmt)
        {
            Kind::Date
        } else {
            Kind::Linear
        };
        let step = field_state("1".to_string(), window, cx);
        let stop = field_state(String::new(), window, cx);
        let typing = [&step, &stop].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_fill_series(window, cx),
                InputEvent::Change => {
                    if let Session::Entry(dialog) = &mut this.fill_series {
                        dialog.refused = None;
                        dialog.refused_target = None;
                    }
                    cx.notify();
                }
                _ => {}
            })
        });
        let dialog = Dialog {
            origin,
            axis,
            kind,
            unit: Unit::Day,
            step,
            stop,
            refused: None,
            refused_target: None,
            focus: cx.focus_handle(),
            axis_focus: cx.focus_handle().tab_stop(true),
            kind_focus: cx.focus_handle().tab_stop(true),
            unit_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            _typing: typing,
        };
        window.focus(&dialog.axis_focus, cx);
        self.fill_series = Session::Entry(Box::new(dialog));
        cx.notify();
    }
}
