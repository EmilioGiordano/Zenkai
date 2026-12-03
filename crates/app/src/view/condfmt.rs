use std::sync::atomic::Ordering;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{
    EngineError, HighlightRule, Preset, Repeats, ValueField, ValueProblem, ValueRefused,
};
use zenkai_i18n::t;
use zenkai_types::{CellPos, CellStyle, Range, WorkbookId};

use super::condfmt_combo::OpenList;
use super::condfmt_preview::PreviewKey;
use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::condfmt::reference::{absolute, with_clicked_cell};
use crate::condfmt::{RuleKind, build_rule};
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

enum Verdict {
    Ignore,
    Stale,
    StillCalculating,
    Add(HighlightRule),
    Valid,
    Refused {
        text: String,
        focus: Option<ValueField>,
    },
    Failed(EngineError),
}

// Leaving a field only shows what is wrong; OK is what takes the user back to it, so Tab out of
// an empty field never traps the keyboard.
fn verdict(check: Option<Check>, apply: bool) -> Verdict {
    match check {
        None => Verdict::Ignore,
        Some(Check::Stale) => Verdict::Stale,
        Some(Check::Busy) if apply => Verdict::StillCalculating,
        Some(Check::Busy) => Verdict::Ignore,
        Some(Check::Done {
            rule,
            outcome: Ok(None),
        }) if apply => Verdict::Add(rule),
        Some(Check::Done {
            outcome: Ok(None), ..
        }) => Verdict::Valid,
        Some(Check::Done {
            outcome: Ok(Some(refused)),
            ..
        }) => Verdict::Refused {
            text: refusal_text(&refused),
            focus: apply.then_some(refused.field),
        },
        Some(Check::Done {
            outcome: Err(EngineError::UnknownSheet(_)),
            ..
        }) => Verdict::Refused {
            text: t!("condfmt.unknown_sheet").to_string(),
            focus: None,
        },
        Some(Check::Done {
            outcome: Err(error),
            ..
        }) => Verdict::Failed(error),
    }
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
        let rule = build_rule(dialog.kind, &first, &second, dialog.repeats);
        let Some(mut workbook) = document.workbook_mut() else {
            return Some(Check::Busy);
        };
        let outcome =
            workbook.highlight_rule_refusal(dialog.origin.sheet, &dialog.selection, &rule);
        Some(Check::Done { rule, outcome })
    }

    fn validate_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>, apply: bool) {
        match verdict(self.check_condfmt(cx), apply) {
            Verdict::Ignore => {}
            Verdict::Stale => self.close_condfmt_with_stale(window, cx),
            Verdict::StillCalculating => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            }
            Verdict::Add(rule) => self.start_condfmt_add(window, cx, rule),
            Verdict::Valid => self.refuse_condfmt(None, cx),
            Verdict::Refused { text, focus } => {
                self.refuse_condfmt(Some(text), cx);
                if let Some(field) = focus {
                    self.focus_condfmt_field(field, window, cx);
                }
            }
            Verdict::Failed(error) => self.notify(Severity::Error, error.to_string(), cx),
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

#[cfg(test)]
mod tests {
    use zenkai_engine::{HighlightRule, ValueField, ValueProblem, ValueRefused};

    use super::{Check, Verdict, verdict};

    fn empty_first_field() -> Option<Check> {
        Some(Check::Done {
            rule: HighlightRule::GreaterThan(String::new()),
            outcome: Ok(Some(ValueRefused {
                field: ValueField::First,
                problem: ValueProblem::Empty,
            })),
        })
    }

    fn valid() -> Option<Check> {
        Some(Check::Done {
            rule: HighlightRule::GreaterThan("1".to_string()),
            outcome: Ok(None),
        })
    }

    #[test]
    fn leaving_a_refused_field_shows_the_reason_without_taking_the_focus_back() {
        assert!(matches!(
            verdict(empty_first_field(), false),
            Verdict::Refused { focus: None, .. }
        ));
    }

    #[test]
    fn ok_on_a_refused_field_takes_the_user_back_to_it() {
        assert!(matches!(
            verdict(empty_first_field(), true),
            Verdict::Refused {
                focus: Some(ValueField::First),
                ..
            }
        ));
    }

    #[test]
    fn a_valid_rule_is_added_on_ok_and_only_cleared_of_refusals_on_blur() {
        assert!(matches!(verdict(valid(), true), Verdict::Add(_)));
        assert!(matches!(verdict(valid(), false), Verdict::Valid));
    }

    #[test]
    fn a_busy_workbook_warns_on_ok_and_stays_silent_on_blur() {
        assert!(matches!(
            verdict(Some(Check::Busy), true),
            Verdict::StillCalculating
        ));
        assert!(matches!(verdict(Some(Check::Busy), false), Verdict::Ignore));
    }
}
