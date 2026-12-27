use std::sync::atomic::Ordering;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{Preset, Repeats, ValueField};
use zenkai_i18n::t;
use zenkai_types::{CellPos, CellStyle, Range, WorkbookId};

use super::condfmt_combo::OpenList;
use super::condfmt_preview::PreviewKey;
use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::condfmt::RuleKind;
use crate::condfmt::reference::{absolute, with_clicked_cell};
use crate::document::EditMark;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewNote {
    Live,
    TooMany,
    Unavailable,
}

pub(super) struct Dialog {
    pub(super) origin: Origin,
    pub(super) kind: RuleKind,
    pub(super) selection: [Range; 1],
    pub(super) first: Entity<InputState>,
    pub(super) second: Entity<InputState>,
    pub(super) preset: Preset,
    pub(super) repeats: Repeats,
    pub(super) refused: Option<String>,
    pub(super) preview: Vec<(CellPos, CellStyle)>,
    pub(super) preview_note: PreviewNote,
    pub(super) preview_key: Option<PreviewKey>,
    pub(super) open_list: Option<OpenList>,
    pub(super) focus: FocusHandle,
    pub(super) list_focus: FocusHandle,
    pub(super) choice_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    _typing: [Subscription; 2],
}

impl Dialog {
    pub(super) fn texts(&self, cx: &App) -> (String, String) {
        (
            self.first.read(cx).value().to_string(),
            self.second.read(cx).value().to_string(),
        )
    }

    pub(super) fn input_of(&self, field: ValueField) -> &Entity<InputState> {
        match field {
            ValueField::First => &self.first,
            ValueField::Second => &self.second,
        }
    }
}

#[derive(Default)]
pub(super) enum CondFmt {
    #[default]
    Idle,
    Dialog(Box<Dialog>),
    Alert(Box<super::condfmt_clear::Alert>),
    Reading(Box<super::condfmt_clear::Reading>),
    Working(Box<super::condfmt_job::Working>),
}

fn field_state(
    initial: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial))
}

impl Workspace {
    // A read that outlives a switch to another workbook is no reason to refuse commands there.
    pub(super) fn condfmt_is_busy(&self) -> bool {
        match &self.condfmt {
            CondFmt::Working(_) => true,
            CondFmt::Reading(reading) => {
                Some(reading.origin.document) == self.documents.active_id()
            }
            CondFmt::Idle | CondFmt::Dialog(_) | CondFmt::Alert(_) => false,
        }
    }

    pub(super) fn condfmt_sheet_locked(&self) -> bool {
        matches!(self.condfmt, CondFmt::Dialog(_) | CondFmt::Alert(_))
    }

    // While a rule is added or cleared the grid takes no edits and drops keystrokes, so none
    // is replayed when it ends.
    pub(super) fn condfmt_blocks_editing(&self) -> bool {
        match (&self.condfmt, self.documents.active_id()) {
            (CondFmt::Working(working), Some(id)) => working.document == id,
            (CondFmt::Reading(reading), Some(id)) => reading.origin.document == id,
            _ => false,
        }
    }

    pub(super) fn condfmt_guard(&mut self, cx: &mut Context<Self>) -> bool {
        if self.condfmt_is_busy() {
            self.notify(Severity::Info, t!("condfmt.ignored_while_busy"), cx);
            return false;
        }
        if self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.move_copy.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.text_columns_open()
            || self.fill_series_is_open()
            || self.user_is_editing(cx)
        {
            return false;
        }
        true
    }

    pub(super) fn open_condfmt(
        &mut self,
        kind: RuleKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.condfmt {
            CondFmt::Dialog(_) | CondFmt::Alert(_) => {
                self.focus_condfmt_first(window, cx);
                return;
            }
            CondFmt::Reading(_) | CondFmt::Working(_) | CondFmt::Idle => {}
        }
        if !self.condfmt_guard(cx) {
            return;
        }
        if self.refuse_several_areas(cx) {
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
        let origin = Origin::of(document, selection);
        let first_text = match kind {
            RuleKind::Duplicates => String::new(),
            _ => absolute(selection.active),
        };
        let first = field_state(first_text, window, cx);
        let second = field_state(String::new(), window, cx);
        let typing = [&first, &second].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_condfmt(window, cx),
                InputEvent::Change => this.condfmt_changed(cx),
                InputEvent::Blur => this.validate_condfmt(window, cx, false),
                _ => {}
            })
        });
        self.condfmt = CondFmt::Dialog(Box::new(Dialog {
            origin,
            kind,
            selection: [selection.range()],
            first,
            second,
            preset: Preset::LightRedFillDarkRedText,
            repeats: Repeats::Duplicate,
            refused: None,
            preview: Vec::new(),
            preview_note: PreviewNote::Live,
            preview_key: None,
            open_list: None,
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle().tab_stop(true),
            choice_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            _typing: typing,
        }));
        self.focus_condfmt_first(window, cx);
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn focus_condfmt_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Dialog(dialog) if dialog.kind == RuleKind::Duplicates => {
                window.focus(&dialog.choice_focus, cx);
            }
            CondFmt::Dialog(dialog) => {
                dialog.first.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
            }
            CondFmt::Alert(alert) => window.focus(&alert.cancel_focus, cx),
            CondFmt::Idle | CondFmt::Reading(_) | CondFmt::Working(_) => {}
        }
        cx.notify();
    }

    pub(super) fn point_condfmt_at(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_condfmt_list(cx);
        let Some(pos) = self.grid.read(cx).cell_at(position) else {
            return;
        };
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let into = match dialog.kind {
            RuleKind::Between if dialog.second.focus_handle(cx).is_focused(window) => {
                &dialog.second
            }
            _ => &dialog.first,
        };
        let Some(text) = with_clicked_cell(&into.read(cx).value(), pos) else {
            return;
        };
        into.update(cx, |state, cx| state.set_value(text, window, cx));
        self.condfmt_changed(cx);
        cx.notify();
    }

    fn condfmt_changed(&mut self, cx: &mut Context<Self>) {
        if let CondFmt::Dialog(dialog) = &mut self.condfmt {
            dialog.refused = None;
        }
        self.request_condfmt_preview(cx);
    }

    // Esc in the grid and the palette command: the rule being added or cleared is rolled back,
    // unless it was already written.
    pub(super) fn cancel_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Working(working) => working.cancel.store(true, Ordering::Relaxed),
            CondFmt::Reading(_) => self.discard_condfmt_read(cx),
            CondFmt::Idle | CondFmt::Dialog(_) | CondFmt::Alert(_) => return,
        }
        self.focus_grid(window, cx);
    }

    // The workbook on screen changes: a dialog or alert of the one that left would act on the next.
    pub(super) fn close_condfmt_dialog(&mut self) {
        if self.condfmt_sheet_locked() {
            self.condfmt = CondFmt::Idle;
        }
    }

    pub(super) fn close_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.condfmt_sheet_locked() {
            return;
        }
        self.condfmt = CondFmt::Idle;
        self.focus_grid(window, cx);
        self.fetch_cells(crate::refresh::CellsRefresh::Merge, cx);
    }

    pub(super) fn close_condfmt_with_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_condfmt(window, cx);
        self.notify(Severity::Warning, t!("condfmt.stale"), cx);
    }

    // The edit was not queued: another job holds the grid. A read-only workbook already told
    // the user so.
    pub(super) fn refuse_unqueued_condfmt(&mut self, cx: &mut Context<Self>) {
        if self
            .documents
            .active()
            .is_some_and(|document| !document.read_only)
        {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
        }
    }

    // Puts the document back as it was when a rule edit ended up writing nothing.
    pub(super) fn forget_unchanged_condfmt(&mut self, id: WorkbookId, mark: EditMark) {
        let forgotten = self
            .documents
            .get_mut(id)
            .is_some_and(|document| document.forget_unchanged_edit(mark));
        if forgotten {
            self.retitle = true;
        }
    }
}
