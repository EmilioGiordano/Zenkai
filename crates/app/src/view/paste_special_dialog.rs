use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{Engine, Operation};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range};

use super::paste_special_run::{CancelPaste, PasteKind, Pasting, Stage};
use super::remove_duplicates::{Duplicates, Origin};
use super::waiting_paste::PasteCommand;
use super::{Severity, Workspace};
use crate::actions::{
    ApplyPasteSpecial, CancelPasteSpecial, ClosePasteSpecial, ClosePasteSpecialWarning,
    ConfirmPasteSpecialWarning, PasteSpecial, PasteSpecialDown, PasteSpecialOperationDown,
    PasteSpecialOperationUp, PasteSpecialUp, TogglePasteSpecialSkipBlanks,
    TogglePasteSpecialTranspose,
};
use crate::dialog_focus;
use crate::filter::visible::{PasteAction, PasteRoute, paste_route};
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Content, Merges, Refusal};
use crate::paste_special::State;

const TAB_STOPS: usize = 6;
const TAB_STOPS_WITHOUT_OPERATION: usize = 5;
const TAB_STOPS_AFTER_CUT: usize = 3;

pub(super) struct PasteSpecialDialog {
    pub(super) state: State,
    origin: Origin,
    clip: Arc<InternalClip>,
    pub(super) focus: FocusHandle,
    pub(super) group_focus: FocusHandle,
    pub(super) operation_focus: FocusHandle,
    pub(super) skip_focus: FocusHandle,
    pub(super) transpose_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
}

impl PasteSpecialDialog {
    pub(super) fn new(
        state: State,
        origin: Origin,
        clip: Arc<InternalClip>,
        cx: &mut Context<Workspace>,
    ) -> PasteSpecialDialog {
        let cut = state.is_cut();
        PasteSpecialDialog {
            state,
            origin,
            focus: cx.focus_handle(),
            group_focus: cx.focus_handle().tab_stop(true),
            operation_focus: cx.focus_handle().tab_stop(!cut),
            skip_focus: cx.focus_handle().tab_stop(!cut),
            transpose_focus: cx.focus_handle().tab_stop(!cut),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            clip,
        }
    }
}

impl Workspace {
    // The copy made here that is still what the clipboard holds: text from another app, or
    // a copy since replaced, is for plain Paste.
    pub(super) fn current_clip(&self, cx: &App) -> Option<Arc<InternalClip>> {
        let text = cx.read_from_clipboard().and_then(|item| item.text())?;
        self.clipboard_source
            .clone()
            .filter(|clip| clip.text == text)
    }

    // Also while a job of one of them runs with nothing on screen.
    pub(super) fn another_dialog_is_open(&self) -> bool {
        self.a_dialog_covers_the_cells()
            || self.paste_run.is_some()
            || self.fill_series_is_open()
            || !matches!(self.duplicates, Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
    }

    // Excel's Ctrl+Alt+V: what to paste of the cells copied here, and whether to turn them over.
    pub(super) fn open_paste_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = &self.paste_special {
            window.focus(&dialog.group_focus, cx);
            return;
        }
        if self.prompts.blocks_input() || self.another_dialog_is_open() || self.user_is_editing(cx)
        {
            return;
        }
        if self.refuse_read_only(cx) || self.refuse_several_areas(cx) {
            return;
        }
        if self.paste_waits(PasteCommand::Special, window, cx) {
            return;
        }
        let Some(clip) = self.current_clip(cx) else {
            self.notify(Severity::Info, t!("notice.paste_special_empty"), cx);
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let origin = Origin::of(document, self.grid.read(cx).selection());
        let dialog = PasteSpecialDialog::new(State::new(clip.cut), origin, clip, cx);
        window.focus(&dialog.group_focus, cx);
        self.paste_special = Some(dialog);
        cx.notify();
    }

    pub(super) fn close_paste_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.paste_special.take().is_some() {
            self.focus_grid(window, cx);
        }
    }

    pub(super) fn apply_paste_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.paste_special.take() else {
            return;
        };
        self.focus_grid(window, cx);
        let choice = dialog.state.choice();
        let Some(clip) = self
            .current_clip(cx)
            .filter(|clip| Arc::ptr_eq(clip, &dialog.clip))
        else {
            self.notify(Severity::Info, t!("notice.paste_special_empty"), cx);
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheet = document.sheet;
        let selection = self.grid.read(cx).selection();
        let origin = Origin::of(document, selection);
        let facts = document.workbook().map(|workbook| {
            (
                workbook.merged(clip.sheet),
                workbook.merged(sheet),
                workbook.used_end(sheet),
            )
        });
        let Some((source_merged, target_merged, used_end)) = facts else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let merges = Merges {
            source: &source_merged,
            target: &target_merged,
        };
        let target = match clip.special_target(
            sheet,
            selection.range(),
            used_end,
            choice.orientation,
            merges,
        ) {
            Ok(Some(target)) => target,
            Ok(None) => return,
            Err(refusal) => {
                self.notify(Severity::Warning, refusal_text(refusal), cx);
                return;
            }
        };
        let action = if clip.cut {
            PasteAction::Cut
        } else {
            PasteAction::Copy
        };
        let route = paste_route(
            self.filter_view(),
            self.grid.read(cx).layout(),
            selection.range(),
            clip.pasted_size(choice.orientation),
            target,
            action,
        );
        let runs = match route {
            PasteRoute::Refuse => {
                self.notify(Severity::Warning, t!("filter.paste_refused"), cx);
                return;
            }
            PasteRoute::FillSelection => {
                let layout = self.grid.read(cx).layout();
                layout
                    .shown_row_runs(target.start.row, target.end.row)
                    .into_iter()
                    .map(|(first, last)| {
                        Range::new(
                            CellPos::new(first, target.start.col),
                            CellPos::new(last, target.end.col),
                        )
                    })
                    .collect()
            }
            PasteRoute::Plain => vec![target],
        };
        if runs.is_empty() {
            return;
        }
        let pasting = Pasting {
            origin,
            state: dialog.state,
            kind: PasteKind::Special,
            clip,
            target,
            runs,
            cancel: CancelPaste::default(),
        };
        self.begin_paste_special(pasting, window, cx);
    }

    // The dialog as it was, for a warning that was cancelled: the choices kept, the ring on OK.
    pub(super) fn reopen_paste_special(
        &mut self,
        pasting: Pasting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Pasting {
            state,
            origin,
            clip,
            ..
        } = pasting;
        let dialog = PasteSpecialDialog::new(state, origin, clip, cx);
        window.focus(&dialog.ok_focus, cx);
        self.paste_special = Some(dialog);
        cx.notify();
    }

    // Where the dialog, or the warning that took its place, was opened.
    pub(super) fn paste_special_window_origin(&self) -> Option<&Origin> {
        match (&self.paste_special, &self.paste_run) {
            (Some(dialog), _) => Some(&dialog.origin),
            (None, Some(run)) if matches!(run.stage, Stage::Alert(_)) => Some(&run.pasting.origin),
            _ => None,
        }
    }

    // They belong to the sheet they were opened on. A paste already running goes on, or stops
    // with a notice of its own.
    pub(super) fn drop_paste_special_windows(&mut self) {
        self.paste_special = None;
        if self
            .paste_run
            .as_ref()
            .is_some_and(|run| matches!(run.stage, Stage::Alert(_)))
        {
            self.paste_run = None;
        }
    }

    fn change_paste_special(&mut self, change: impl FnOnce(&mut State), cx: &mut Context<Self>) {
        if let Some(dialog) = self.paste_special.as_mut() {
            change(&mut dialog.state);
            cx.notify();
        }
    }

    pub(super) fn pick_paste_special(
        &mut self,
        content: Content,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_paste_special(|state| state.pick(content), cx);
        if let Some(dialog) = &self.paste_special {
            window.focus(&dialog.group_focus, cx);
        }
    }

    pub(super) fn click_paste_special_transpose(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_paste_special(State::toggle_transpose, cx);
        if let Some(dialog) = &self.paste_special {
            window.focus(&dialog.transpose_focus, cx);
        }
    }

    pub(super) fn click_paste_special_skip_blanks(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_paste_special(State::toggle_skip_blanks, cx);
        if let Some(dialog) = &self.paste_special {
            window.focus(&dialog.skip_focus, cx);
        }
    }

    pub(super) fn pick_paste_special_operation(
        &mut self,
        operation: Operation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_paste_special(|state| state.pick_operation(operation), cx);
        if let Some(dialog) = &self.paste_special {
            window.focus(&dialog.operation_focus, cx);
        }
    }

    pub(super) fn cycle_paste_special_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &self.paste_special else {
            return;
        };
        let stops = if dialog.state.is_cut() {
            TAB_STOPS_AFTER_CUT
        } else if dialog.state.offers_operations() {
            TAB_STOPS
        } else {
            TAB_STOPS_WITHOUT_OPERATION
        };
        dialog_focus::cycle(&dialog.focus, stops, forward, window, cx);
    }

    pub(super) fn with_paste_special_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(
            cx.listener(|this, _: &PasteSpecial, window, cx| this.open_paste_special(window, cx)),
        )
        .on_action(cx.listener(|this, _: &ClosePasteSpecial, window, cx| {
            this.close_paste_special(window, cx)
        }))
        .on_action(cx.listener(|this, _: &ApplyPasteSpecial, window, cx| {
            this.apply_paste_special(window, cx)
        }))
        .on_action(cx.listener(|this, _: &PasteSpecialUp, _, cx| {
            this.change_paste_special(|state| state.step(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &PasteSpecialDown, _, cx| {
            this.change_paste_special(|state| state.step(1), cx)
        }))
        .on_action(cx.listener(|this, _: &TogglePasteSpecialTranspose, _, cx| {
            this.change_paste_special(State::toggle_transpose, cx)
        }))
        .on_action(cx.listener(|this, _: &PasteSpecialOperationUp, _, cx| {
            this.change_paste_special(|state| state.step_operation(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &PasteSpecialOperationDown, _, cx| {
            this.change_paste_special(|state| state.step_operation(1), cx)
        }))
        .on_action(
            cx.listener(|this, _: &TogglePasteSpecialSkipBlanks, _, cx| {
                this.change_paste_special(State::toggle_skip_blanks, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &ConfirmPasteSpecialWarning, window, cx| {
                this.confirm_paste_warning(window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &ClosePasteSpecialWarning, window, cx| {
                this.close_paste_warning(window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &CancelPasteSpecial, _, cx| this.cancel_paste_special(cx)))
    }
}

fn refusal_text(refusal: Refusal) -> SharedString {
    match refusal {
        Refusal::PastSheetEdge => t!("notice.paste_past_sheet_edge").into(),
        Refusal::TransposeBlocked => t!("notice.paste_special_transpose_overlap").into(),
        Refusal::Merged(range) => t!("notice.paste_special_merged", range = range).into(),
        Refusal::Shape { rows, cols } => {
            t!("notice.paste_special_shape", rows = rows, cols = cols).into()
        }
    }
}
