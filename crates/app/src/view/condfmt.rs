use std::sync::atomic::Ordering;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{EngineError, Preset, ValueField, ValueProblem, ValueRefused};
use zenkai_grid::{GridCell, Selection};
use zenkai_i18n::t;
use zenkai_types::{CellPos, CellStyle, Range, WorkbookId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::condfmt::{RuleKind, build_rule, preview::StylePreview};
use crate::document::{Document, EditMark};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RefuseField {
    First,
    Second,
}

pub(super) struct InPlace {
    pub(super) text: String,
    pub(super) field: Option<RefuseField>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewNote {
    Live,
    TooMany,
    Unavailable,
}

pub(super) struct Dialog {
    pub(super) origin: Origin,
    pub(super) kind: RuleKind,
    pub(super) selection: Vec<Range>,
    pub(super) first: Entity<InputState>,
    pub(super) second: Entity<InputState>,
    pub(super) preset: Preset,
    pub(super) unique: bool,
    pub(super) refused: Option<InPlace>,
    pub(super) preview: Vec<(CellPos, CellStyle)>,
    pub(super) preview_note: PreviewNote,
    pub(super) preview_request: u64,
    pub(super) preview_snapshot: (String, String, Preset, bool),
    pub(super) focus: FocusHandle,
    pub(super) list_focus: FocusHandle,
    pub(super) choice_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    _typing: [Subscription; 2],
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

pub(super) fn refusal_text(refused: &ValueRefused) -> String {
    match refused.problem {
        ValueProblem::Empty => t!("condfmt.empty").to_string(),
        ValueProblem::TooLong => {
            t!("condfmt.too_long", count = zenkai_engine::MAX_VALUE_CHARS).to_string()
        }
        ValueProblem::NotAFormula => t!("condfmt.not_formula").to_string(),
    }
}

fn engine_refusal_text(error: &EngineError) -> Option<(String, Option<RefuseField>)> {
    let message = error.to_string();
    if message.contains("select the cells") {
        Some((t!("condfmt.select_cells").to_string(), None))
    } else if message.contains("at most") {
        Some((t!("condfmt.too_many_areas", count = 64).to_string(), None))
    } else if message.contains("Unknown sheet") || message.contains("no longer exists") {
        Some((t!("condfmt.unknown_sheet").to_string(), None))
    } else {
        None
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
        let active = selection.active;
        let first_text = match kind {
            RuleKind::Duplicates => String::new(),
            _ => absolute(active),
        };
        let first = field_state(first_text, window, cx);
        let second = field_state(String::new(), window, cx);
        let typing = [&first, &second].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_condfmt(window, cx),
                InputEvent::Change => this.condfmt_changed(cx),
                InputEvent::Blur => this.condfmt_blurred(window, cx),
                _ => {}
            })
        });
        let dialog = Dialog {
            origin,
            kind,
            selection: vec![selection.range()],
            first,
            second,
            preset: Preset::LightRedFillDarkRedText,
            unique: false,
            refused: None,
            preview: Vec::new(),
            preview_note: PreviewNote::Live,
            preview_request: 0,
            preview_snapshot: (
                String::new(),
                String::new(),
                Preset::LightRedFillDarkRedText,
                false,
            ),
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle().tab_stop(true),
            choice_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            _typing: typing,
        };
        self.condfmt = CondFmt::Dialog(Box::new(dialog));
        self.focus_condfmt_first(window, cx);
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    fn focus_condfmt_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        if dialog.kind == RuleKind::Duplicates {
            window.focus(&dialog.choice_focus, cx);
        } else {
            dialog.first.update(cx, |state, cx| {
                state.focus(window, cx);
                state.select_all(window, cx);
            });
        }
        cx.notify();
    }

    fn dialog_texts(&self, cx: &App) -> Option<(String, String)> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        Some((
            dialog.first.read(cx).value().to_string(),
            dialog.second.read(cx).value().to_string(),
        ))
    }

    fn condfmt_changed(&mut self, cx: &mut Context<Self>) {
        if let CondFmt::Dialog(dialog) = &mut self.condfmt {
            dialog.refused = None;
        }
        self.request_condfmt_preview(cx);
    }

    fn condfmt_blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.validate_condfmt(window, cx, false);
    }

    pub(super) fn apply_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.validate_condfmt(window, cx, true);
    }

    fn current_dialog(&self, document: &Document) -> bool {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return false;
        };
        document.id == dialog.origin.document
            && document.sheet == dialog.origin.sheet
            && document.generation() == dialog.origin.generation()
            && document.edit_count() == dialog.origin.edits()
    }

    fn validate_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>, apply: bool) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        if !self.current_dialog(document) {
            self.close_condfmt_with_stale(window, cx);
            return;
        }
        let Some(mut workbook) = document.workbook_mut() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let (first, second) = self.dialog_texts(cx).unwrap_or_default();
        let rule = build_rule(dialog.kind, &first, &second, dialog.unique);
        match workbook.highlight_rule_refusal(document.sheet, &dialog.selection, &rule) {
            Ok(None) => {
                if apply {
                    self.start_condfmt_add(window, cx, first, second);
                } else if let CondFmt::Dialog(dialog) = &mut self.condfmt {
                    dialog.refused = None;
                    cx.notify();
                }
            }
            Ok(Some(refused)) => {
                let field = match refused.field {
                    ValueField::First => RefuseField::First,
                    ValueField::Second => RefuseField::Second,
                };
                if let CondFmt::Dialog(dialog) = &mut self.condfmt {
                    dialog.refused = Some(InPlace {
                        text: refusal_text(&refused),
                        field: Some(field),
                    });
                }
                self.focus_condfmt_field(field, window, cx);
                cx.notify();
            }
            Err(error) => {
                if let Some((text, field)) = engine_refusal_text(&error) {
                    if let CondFmt::Dialog(dialog) = &mut self.condfmt {
                        dialog.refused = Some(InPlace { text, field });
                    }
                    cx.notify();
                } else {
                    self.notify(Severity::Error, error.to_string(), cx);
                }
            }
        }
    }

    fn focus_condfmt_field(
        &mut self,
        field: RefuseField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let input = match field {
            RefuseField::First => &dialog.first,
            RefuseField::Second => &dialog.second,
        };
        input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    pub(super) fn cancel_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::take(&mut self.condfmt) {
            CondFmt::Adding(adding) => {
                adding.cancel.store(true, Ordering::Relaxed);
                self.condfmt = CondFmt::Adding(adding);
                self.focus_grid(window, cx);
            }
            CondFmt::Clearing(clearing) => {
                clearing.cancel.store(true, Ordering::Relaxed);
                self.condfmt = CondFmt::Clearing(clearing);
                self.focus_grid(window, cx);
            }
            idle => {
                self.condfmt = idle;
            }
        }
        cx.notify();
    }

    fn request_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !self.current_dialog(document) {
            return;
        }
        let (first, second) = (
            dialog.first.read(cx).value().to_string(),
            dialog.second.read(cx).value().to_string(),
        );
        let snapshot = (first.clone(), second.clone(), dialog.preset, dialog.unique);
        if snapshot == dialog.preview_snapshot {
            return;
        }
        dialog.preview_snapshot = snapshot;
        dialog.preview_request += 1;
        self.refresh_condfmt_preview(cx);
    }

    pub(super) fn refresh_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !self.current_dialog(document) {
            return;
        }
        let (first, second) = (
            dialog.first.read(cx).value().to_string(),
            dialog.second.read(cx).value().to_string(),
        );
        let rule = build_rule(dialog.kind, &first, &second, dialog.unique);
        let preset = dialog.preset;
        let sheet = dialog.origin.sheet;
        let selection = dialog.selection.clone();
        let shown = self
            .grid
            .read(cx)
            .cached_ranges()
            .into_iter()
            .reduce(union_ranges)
            .unwrap_or(selection[0]);
        let outcome = {
            let Some(mut workbook) = document.workbook_mut() else {
                return;
            };
            workbook.preview_highlight_rule(sheet, &selection, &rule, preset, shown)
        };
        match outcome {
            Ok(zenkai_engine::RulePreview::Cells(cells)) => {
                if let CondFmt::Dialog(dialog) = &mut self.condfmt {
                    dialog.preview = cells;
                    dialog.preview_note = PreviewNote::Live;
                }
            }
            Ok(zenkai_engine::RulePreview::TooManyCells) => {
                if let CondFmt::Dialog(dialog) = &mut self.condfmt {
                    dialog.preview.clear();
                    dialog.preview_note = PreviewNote::TooMany;
                }
            }
            Err(_) => {
                if let CondFmt::Dialog(dialog) = &mut self.condfmt {
                    dialog.preview.clear();
                    dialog.preview_note = PreviewNote::Unavailable;
                }
            }
        }
        self.fetch_cells(crate::refresh::CellsRefresh::Merge, cx);
        cx.notify();
    }

    pub(super) fn close_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::take(&mut self.condfmt) {
            CondFmt::Idle => {}
            CondFmt::Dialog(_) | CondFmt::Alert(_) => {
                self.focus_grid(window, cx);
            }
            CondFmt::Adding(adding) => {
                adding.cancel.store(true, Ordering::Relaxed);
                self.condfmt = CondFmt::Adding(adding);
                self.focus_grid(window, cx);
            }
            CondFmt::Clearing(clearing) => {
                clearing.cancel.store(true, Ordering::Relaxed);
                self.condfmt = CondFmt::Clearing(clearing);
                self.focus_grid(window, cx);
            }
        }
        self.fetch_cells(crate::refresh::CellsRefresh::Merge, cx);
        cx.notify();
    }

    fn close_condfmt_with_stale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.condfmt = CondFmt::Idle;
        self.notify(Severity::Warning, t!("condfmt.stale"), cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn condfmt_preview_cells(&self, document: &Document) -> Option<StylePreview> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        if !self.current_dialog(document) || dialog.preview.is_empty() {
            return None;
        }
        Some(StylePreview {
            cells: dialog.preview.clone(),
        })
    }

    pub(super) fn step_condfmt_preset(&mut self, delta: i32, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let presets = Preset::ALL;
        let at = presets
            .iter()
            .position(|preset| *preset == dialog.preset)
            .unwrap_or(0);
        let next = (at as i32 + delta).rem_euclid(presets.len() as i32) as usize;
        dialog.preset = presets[next];
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn toggle_condfmt_unique(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        if dialog.kind == RuleKind::Duplicates {
            dialog.unique = !dialog.unique;
            self.request_condfmt_preview(cx);
            cx.notify();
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

pub(super) trait MarkUnchanged {
    fn mark_unchanged(&self, id: WorkbookId, workspace: &mut Workspace) -> bool;
}

impl MarkUnchanged for EditMark {
    fn mark_unchanged(&self, id: WorkbookId, workspace: &mut Workspace) -> bool {
        let Some(document) = workspace.documents.get_mut(id) else {
            return false;
        };
        document.forget_unchanged_edit(*self)
    }
}
