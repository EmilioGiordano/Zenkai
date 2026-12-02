use std::sync::atomic::Ordering;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{
    EngineError, HighlightRule, Preset, RulePreview, ValueField, ValueProblem, ValueRefused,
};
use zenkai_i18n::t;
use zenkai_types::{CellPos, CellStyle, Range, WorkbookId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::condfmt::{RuleKind, build_rule, preview::StylePreview};
use crate::document::{Document, EditMark};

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
    pub(super) unique: bool,
    pub(super) refused: Option<String>,
    pub(super) preview: Vec<(CellPos, CellStyle)>,
    pub(super) preview_note: PreviewNote,
    preview_snapshot: Option<(String, String, Preset, bool)>,
    pub(super) focus: FocusHandle,
    pub(super) list_focus: FocusHandle,
    pub(super) choice_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    _typing: [Subscription; 2],
}

impl Dialog {
    fn texts(&self, cx: &App) -> (String, String) {
        (
            self.first.read(cx).value().to_string(),
            self.second.read(cx).value().to_string(),
        )
    }

    fn input_of(&self, field: ValueField) -> &Entity<InputState> {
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
    Adding(Box<super::condfmt_add::Adding>),
    Clearing(Box<super::condfmt_clear::Clearing>),
}

enum Check {
    Stale,
    Busy,
    Done {
        rule: HighlightRule,
        outcome: Result<Option<ValueRefused>, EngineError>,
    },
}

pub(super) fn refusal_text(refused: &ValueRefused) -> String {
    match refused.problem {
        ValueProblem::Empty => t!("condfmt.empty").to_string(),
        ValueProblem::TooLong => {
            t!("condfmt.too_long", count = zenkai_engine::MAX_VALUE_CHARS).to_string()
        }
        ValueProblem::NotAFormula => t!("condfmt.not_formula").to_string(),
    }
}

// The dialog sends one area, so only a vanished sheet can come back as a refusal to show in
// place; the other two are the engine's own limits, kept for any caller that sends more.
fn engine_refusal_text(error: &EngineError) -> Option<String> {
    match error {
        EngineError::UnknownSheet(_) => Some(t!("condfmt.unknown_sheet").to_string()),
        EngineError::Rejected(message) if message.contains("select the cells") => {
            Some(t!("condfmt.select_cells").to_string())
        }
        EngineError::Rejected(message) if message.contains("at most") => {
            Some(t!("condfmt.too_many_areas", count = 64).to_string())
        }
        _ => None,
    }
}

fn absolute(active: CellPos) -> String {
    format!("=${}${}", active.col, active.row)
}

fn field_state(
    initial: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial))
}

impl Workspace {
    pub(super) fn condfmt_is_busy(&self) -> bool {
        matches!(self.condfmt, CondFmt::Adding(_) | CondFmt::Clearing(_))
    }

    pub(super) fn condfmt_sheet_locked(&self) -> bool {
        matches!(self.condfmt, CondFmt::Dialog(_) | CondFmt::Alert(_))
    }

    // While a rule is added or cleared the grid takes no edits and drops keystrokes, so none
    // is replayed when it ends.
    pub(super) fn condfmt_blocks_editing(&self) -> bool {
        match (&self.condfmt, self.documents.active_id()) {
            (CondFmt::Adding(adding), Some(id)) => adding.document == id,
            (CondFmt::Clearing(clearing), Some(id)) => clearing.document == id,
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
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || self.goal_seek_is_solving()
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
            unique: false,
            refused: None,
            preview: Vec::new(),
            preview_note: PreviewNote::Live,
            preview_snapshot: None,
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
            CondFmt::Idle | CondFmt::Adding(_) | CondFmt::Clearing(_) => {}
        }
        cx.notify();
    }

    fn focus_condfmt_field(&self, field: ValueField, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        dialog.input_of(field).update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    fn condfmt_changed(&mut self, cx: &mut Context<Self>) {
        if let CondFmt::Dialog(dialog) = &mut self.condfmt {
            dialog.refused = None;
        }
        self.request_condfmt_preview(cx);
    }

    pub(super) fn apply_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.validate_condfmt(window, cx, true);
    }

    fn check_condfmt(&self, cx: &App) -> Option<Check> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        let Some(document) = self.documents.active() else {
            return Some(Check::Stale);
        };
        if !dialog.origin.is_current(document) {
            return Some(Check::Stale);
        }
        let (first, second) = dialog.texts(cx);
        let rule = build_rule(dialog.kind, &first, &second, dialog.unique);
        let Some(mut workbook) = document.workbook_mut() else {
            return Some(Check::Busy);
        };
        let outcome =
            workbook.highlight_rule_refusal(dialog.origin.sheet, &dialog.selection, &rule);
        Some(Check::Done { rule, outcome })
    }

    fn validate_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>, apply: bool) {
        match self.check_condfmt(cx) {
            None => {}
            Some(Check::Stale) => self.close_condfmt_with_stale(window, cx),
            Some(Check::Busy) => {
                if apply {
                    self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                }
            }
            Some(Check::Done {
                rule,
                outcome: Ok(None),
            }) => {
                if apply {
                    self.start_condfmt_add(window, cx, rule);
                } else {
                    self.refuse_condfmt(None, cx);
                }
            }
            Some(Check::Done {
                outcome: Ok(Some(refused)),
                ..
            }) => {
                self.refuse_condfmt(Some(refusal_text(&refused)), cx);
                self.focus_condfmt_field(refused.field, window, cx);
            }
            Some(Check::Done {
                outcome: Err(error),
                ..
            }) => match engine_refusal_text(&error) {
                Some(text) => self.refuse_condfmt(Some(text), cx),
                None => self.notify(Severity::Error, error.to_string(), cx),
            },
        }
    }

    fn refuse_condfmt(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if let CondFmt::Dialog(dialog) = &mut self.condfmt {
            dialog.refused = text;
            cx.notify();
        }
    }

    // Esc in the grid and the palette command: the rule being added or cleared is rolled back.
    pub(super) fn cancel_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Adding(adding) => adding.cancel.store(true, Ordering::Relaxed),
            CondFmt::Clearing(clearing) => clearing.cancel.store(true, Ordering::Relaxed),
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

    fn close_condfmt_with_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_condfmt(window, cx);
        self.notify(Severity::Warning, t!("condfmt.stale"), cx);
    }

    fn request_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let (first, second) = dialog.texts(cx);
        let snapshot = (first, second, dialog.preset, dialog.unique);
        if dialog.preview_snapshot.as_ref() == Some(&snapshot) {
            return;
        }
        dialog.preview_snapshot = Some(snapshot);
        self.refresh_condfmt_preview(cx);
    }

    pub(super) fn refresh_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        self.update_condfmt_preview(cx);
        self.fetch_cells(crate::refresh::CellsRefresh::Merge, cx);
        cx.notify();
    }

    fn evaluate_condfmt_preview(
        &self,
        shown: Option<Range>,
        cx: &App,
    ) -> Option<Result<RulePreview, EngineError>> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        let document = self.documents.active()?;
        if !dialog.origin.is_current(document) {
            return None;
        }
        let (first, second) = dialog.texts(cx);
        let rule = build_rule(dialog.kind, &first, &second, dialog.unique);
        let mut workbook = document.workbook_mut()?;
        Some(workbook.preview_highlight_rule(
            dialog.origin.sheet,
            &dialog.selection,
            &rule,
            dialog.preset,
            shown.unwrap_or(dialog.selection[0]),
        ))
    }

    // Reads the rule over the cells the grid draws, so it runs again when they change.
    pub(super) fn update_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.condfmt, CondFmt::Dialog(_)) {
            return;
        }
        let shown = self
            .grid
            .read(cx)
            .cached_ranges()
            .into_iter()
            .reduce(union_ranges);
        let Some(outcome) = self.evaluate_condfmt_preview(shown, cx) else {
            return;
        };
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        match outcome {
            Ok(RulePreview::Cells(cells)) => {
                dialog.preview = cells;
                dialog.preview_note = PreviewNote::Live;
            }
            Ok(RulePreview::TooManyCells) => {
                dialog.preview.clear();
                dialog.preview_note = PreviewNote::TooMany;
            }
            Err(error) => {
                tracing::debug!(%error, "no live preview for the rule");
                dialog.preview.clear();
                dialog.preview_note = PreviewNote::Unavailable;
            }
        }
    }

    pub(super) fn condfmt_preview_cells(&self, document: &Document) -> Option<StylePreview> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        if !dialog.origin.is_current(document) || dialog.preview.is_empty() {
            return None;
        }
        Some(StylePreview {
            cells: dialog.preview.clone(),
        })
    }

    pub(super) fn step_condfmt_preset(&mut self, delta: isize, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let at = Preset::ALL
            .iter()
            .position(|preset| *preset == dialog.preset)
            .unwrap_or(0);
        let next = at
            .saturating_add_signed(delta)
            .min(Preset::ALL.len().saturating_sub(1));
        self.pick_condfmt_preset(Preset::ALL[next], cx);
    }

    pub(super) fn pick_condfmt_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        dialog.preset = preset;
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn pick_condfmt_unique(&mut self, unique: bool, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        dialog.unique = unique;
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn toggle_condfmt_unique(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let unique = dialog.unique;
        self.pick_condfmt_unique(!unique, cx);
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

pub(super) fn union_ranges(first: Range, second: Range) -> Range {
    Range::new(
        CellPos::new(
            first.start.row.min(second.start.row),
            first.start.col.min(second.start.col),
        ),
        CellPos::new(
            first.end.row.max(second.end.row),
            first.end.col.max(second.end.col),
        ),
    )
}
