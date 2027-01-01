use std::time::Instant;

use gpui_kit::base::h_flex;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, ignoring_early_keys, press_button, pressing};
use super::dialog_controls::dialog_panel;
use super::note_editor::{NoteTarget, Theirs};
use crate::actions::{FocusNextControl, FocusPreviousControl};
use crate::calm::Calm;
use crate::dialog_focus;
use crate::interface_scale::rem_px;

const DIALOG_WIDTH: f32 = 420.0;
const DIALOG_TOP: f32 = 96.0;
const TEXT_LINE_HEIGHT: f32 = 20.0;

pub(super) enum NoteQuestion {
    LosesStyle,
    CellGone,
    ChangedMeanwhile(Theirs),
}

pub(super) struct NoteDialog {
    question: NoteQuestion,
    focus: FocusHandle,
    // The safe answer, which has the focus first.
    safe: FocusHandle,
    other: FocusHandle,
    focus_pending: bool,
    shown_at: Instant,
}

type Answer = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

impl NoteDialog {
    fn new(question: NoteQuestion, cx: &mut Context<Workspace>) -> NoteDialog {
        NoteDialog {
            question,
            focus: cx.focus_handle(),
            safe: cx.focus_handle().tab_stop(true),
            other: cx.focus_handle().tab_stop(true),
            focus_pending: true,
            shown_at: cx.background_executor().now(),
        }
    }
}

impl Workspace {
    // The focus moves when the next frame is drawn: what changed the note may have no window.
    pub(super) fn ask_about_note(&mut self, question: NoteQuestion, cx: &mut Context<Self>) {
        let dialog = NoteDialog::new(question, cx);
        if let Some(editor) = self.note_editor.as_mut() {
            editor.dialog = Some(dialog);
        }
        cx.notify();
    }

    pub(super) fn focus_note_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self
            .note_editor
            .as_ref()
            .and_then(|editor| editor.dialog.as_ref())
        {
            window.focus(&dialog.safe, cx);
        }
    }

    pub(super) fn focus_pending_note_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self
            .note_editor
            .as_mut()
            .and_then(|editor| editor.dialog.as_mut())
            .is_some_and(|dialog| std::mem::take(&mut dialog.focus_pending));
        if pending {
            self.focus_note_dialog(window, cx);
        }
    }

    pub(super) fn close_note_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_mut() else {
            return;
        };
        let Some(dialog) = editor.dialog.take() else {
            return;
        };
        let input = editor.input.clone();
        let original = match &editor.target {
            NoteTarget::Existing { original, .. } => Some(original.clone()),
            NoteTarget::New { .. } => None,
        };
        if matches!(dialog.question, NoteQuestion::LosesStyle)
            && let Some(original) = original
        {
            self.replace_note_editor_text(original, window, cx);
        }
        input.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn edit_styled_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_mut() else {
            return;
        };
        if let NoteTarget::Existing {
            style_confirmed, ..
        } = &mut editor.target
        {
            *style_confirmed = true;
        }
        editor.dialog = None;
        let input = editor.input.clone();
        let current = input.read(cx).value();
        self.enforce_note_length_limit(&current, window, cx);
        input.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn copy_note_text_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.note_editor.as_ref() {
            let text = editor.input.read(cx).value().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        self.finish_closing_note_editor(window, cx);
    }

    fn keep_my_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_mut() else {
            return;
        };
        if let Some(NoteDialog {
            question: NoteQuestion::ChangedMeanwhile(theirs),
            ..
        }) = editor.dialog.take()
        {
            editor.cell = theirs.at;
            editor.target = NoteTarget::Existing {
                author: theirs.author,
                original: theirs.text,
                styled: theirs.styled,
                style_confirmed: true,
            };
            editor.conflict = None;
            self.close_note_editor(window, cx);
        }
    }

    fn cycle_note_dialog_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self
            .note_editor
            .as_ref()
            .and_then(|editor| editor.dialog.as_ref())
        {
            dialog_focus::cycle(&dialog.focus, 2, forward, window, cx);
        }
    }

    pub(super) fn render_note_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.note_editor.as_ref()?.dialog.as_ref()?;
        let calm = Calm::of(cx);
        let (body, safe, other): (_, (_, _, Answer), (_, _, Answer)) = match &dialog.question {
            NoteQuestion::LosesStyle => (
                t!("note.style_body"),
                (
                    "note-style-cancel",
                    t!("button.cancel"),
                    Workspace::close_note_dialog,
                ),
                (
                    "note-style-go-on",
                    t!("note.style_go_on"),
                    Workspace::edit_styled_note,
                ),
            ),
            NoteQuestion::CellGone => (
                t!("note.cell_gone"),
                (
                    "note-gone-copy",
                    t!("note.copy_text"),
                    Workspace::copy_note_text_and_close,
                ),
                (
                    "note-gone-discard",
                    t!("note.discard_text"),
                    Workspace::finish_closing_note_editor,
                ),
            ),
            NoteQuestion::ChangedMeanwhile(_) => (
                t!("note.changed_meanwhile"),
                (
                    "note-conflict-keep-theirs",
                    t!("note.keep_theirs"),
                    Workspace::copy_note_text_and_close,
                ),
                (
                    "note-conflict-keep-mine",
                    t!("note.keep_mine"),
                    Workspace::keep_my_note,
                ),
            ),
        };
        let title =
            matches!(dialog.question, NoteQuestion::LosesStyle).then(|| t!("note.style_title"));
        let button = |(id, label, answer): (&'static str, &'static str, Answer), focus, look| {
            let button = press_button(id, label, focus, look, (window, cx), pressing(cx, answer))
                .debug_selector(|| id.to_string());
            ignoring_early_keys(button, dialog.shown_at)
        };
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(button(other, &dialog.other, ButtonLook::Standard))
            .child(button(safe, &dialog.safe, ButtonLook::Primary));
        let panel = dialog_panel(&calm, DIALOG_WIDTH)
            .id("note-dialog")
            .debug_selector(|| "note-dialog".to_string())
            .key_context("NoteDialog")
            .track_focus(&dialog.focus)
            .role(Role::AlertDialog)
            .aria_label(title.unwrap_or(body))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_note_dialog_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_note_dialog_focus(false, window, cx)
            }))
            .children(title.map(|title| {
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(title)
            }))
            .child(
                div()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .text_color(calm.ink)
                    .child(body),
            )
            .child(footer);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .absolute()
                        .top(rem_px(DIALOG_TOP))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(panel),
                ),
        )
    }
}
