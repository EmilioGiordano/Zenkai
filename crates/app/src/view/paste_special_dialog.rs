use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{Engine, Orientation};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range};

use super::remove_duplicates::Duplicates;
use super::{Severity, Workspace};
use crate::actions::{
    ApplyPasteSpecial, ClosePasteSpecial, PasteSpecial, PasteSpecialDown, PasteSpecialUp,
    TogglePasteSpecialTranspose,
};
use crate::dialog_focus;
use crate::filter::visible::{PasteAction, PasteRoute, paste_route};
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Content, Merges, Refusal};
use crate::paste_special::State;

const TAB_STOPS: usize = 4;
const TAB_STOPS_AFTER_CUT: usize = 3;

pub(super) struct PasteSpecialDialog {
    pub(super) state: State,
    clip: Arc<InternalClip>,
    pub(super) focus: FocusHandle,
    pub(super) group_focus: FocusHandle,
    pub(super) transpose_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
}

impl Workspace {
    // The copy made here that is still what the clipboard holds: text from another app, or
    // a copy since replaced, is for plain Paste.
    fn current_clip(&self, cx: &App) -> Option<Arc<InternalClip>> {
        let text = cx.read_from_clipboard().and_then(|item| item.text())?;
        self.clipboard_source
            .clone()
            .filter(|clip| clip.text == text)
    }

    fn another_dialog_is_open(&self) -> bool {
        self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, Duplicates::Idle)
            || self.condfmt_sheet_locked()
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
        let Some(clip) = self.current_clip(cx) else {
            self.notify(Severity::Warning, t!("notice.paste_special_empty"), cx);
            return;
        };
        let dialog = PasteSpecialDialog {
            state: State::new(clip.cut),
            focus: cx.focus_handle(),
            group_focus: cx.focus_handle().tab_stop(true),
            transpose_focus: cx.focus_handle().tab_stop(!clip.cut),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            clip,
        };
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
            self.notify(Severity::Warning, t!("notice.paste_special_empty"), cx);
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheet = document.sheet;
        let origin = self.grid.read(cx).selection().active;
        let merged = match choice.orientation {
            Orientation::AsCopied => Some((Vec::new(), Vec::new())),
            Orientation::Transposed => document
                .workbook()
                .map(|workbook| (workbook.merged(clip.sheet), workbook.merged(sheet))),
        };
        let Some((source_merged, target_merged)) = merged else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let merges = Merges {
            source: &source_merged,
            target: &target_merged,
        };
        if let Some(refusal) = clip.special_refusal(sheet, origin, choice.orientation, merges) {
            let notice = match refusal {
                Refusal::PastSheetEdge => t!("notice.paste_past_sheet_edge"),
                Refusal::TransposeBlocked => t!("notice.paste_special_transpose_overlap"),
            };
            self.notify(Severity::Warning, notice, cx);
            return;
        }
        let (height, width) = clip.pasted_size(choice.orientation);
        let end = CellPos::new(
            origin.row.offset(i64::from(height.saturating_sub(1))),
            origin.col.offset(i64::from(width.saturating_sub(1))),
        );
        let action = if clip.cut {
            PasteAction::Cut
        } else {
            PasteAction::Copy
        };
        let route = paste_route(
            self.filter_view(),
            self.grid.read(cx).layout(),
            Range::single(origin),
            (height, width),
            Range::new(origin, end),
            action,
        );
        if route == PasteRoute::Refuse {
            self.notify(Severity::Warning, t!("filter.paste_refused"), cx);
            return;
        }
        // A cut ends with its first paste, as in Excel; a copy stays ready.
        let keep = (!clip.cut).then(|| clip.clone());
        let cut_source = clip.cut.then_some(clip.range);
        self.edit(window, cx, move |workbook| {
            clip.paste_special(workbook, sheet, origin, choice)
        });
        self.clipboard_source = keep;
        self.forget_review_range(sheet, Range::new(origin, end), cx);
        if let Some(source) = cut_source {
            self.forget_review_range(sheet, source, cx);
        }
        self.grid.update(cx, |grid, cx| {
            grid.set_marquee(None, cx);
            grid.select(origin, end, cx);
        });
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
        } else {
            TAB_STOPS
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
    }
}
