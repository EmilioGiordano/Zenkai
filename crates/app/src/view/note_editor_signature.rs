use gpui_kit::base::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{in_place, pressable, pressing};
use super::note_editor::NoteTarget;
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::note_card::{AUTHOR_FONT_SIZE, AUTHOR_LINE_HEIGHT};

pub(super) const SIGNATURE_ROW_HEIGHT: f32 = 22.0;
pub(super) const SIGNATURE_BUTTON_RESERVE: f32 = 26.0;
pub(super) const SIGNATURE_BACK_PADDING: f32 = 8.0;
const BUTTON_SIZE: f32 = 22.0;
const BUTTON_RADIUS: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SignatureMode {
    Signed,
    Unsigned,
}

impl SignatureMode {
    pub(super) fn author(self, cx: &App) -> Option<&str> {
        match self {
            SignatureMode::Signed => note_signature(cx),
            SignatureMode::Unsigned => None,
        }
    }

    pub(super) fn toggled(self) -> SignatureMode {
        match self {
            SignatureMode::Signed => SignatureMode::Unsigned,
            SignatureMode::Unsigned => SignatureMode::Signed,
        }
    }
}

pub(super) fn note_signature(cx: &App) -> Option<&str> {
    crate::agent_settings::settings(cx)
        .general
        .note_signature()
}

pub(super) fn render_signature_row(
    name: SharedString,
    mode: SignatureMode,
    focus: &FocusHandle,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let ring = keyboard_focus(focus, window, cx);
    let (wash, active, ink) = (calm.row_wash, calm.secondary_active, calm.ink);
    let row = h_flex()
        .id("note-editor-signature")
        .debug_selector(|| "note-editor-signature".to_string())
        .flex_none()
        .h(px(SIGNATURE_ROW_HEIGHT))
        .items_center()
        .justify_between()
        .gap_1()
        .min_w_0();

    match mode {
        SignatureMode::Signed => {
            let off = div()
                .id("note-signature-off")
                .debug_selector(|| "note-signature-off".to_string())
                .role(Role::Button)
                .aria_label(t!("note.do_not_sign"))
                .tooltip(|window, cx| Tooltip::new(t!("note.do_not_sign")).build(window, cx))
                .w(px(BUTTON_SIZE))
                .h(px(BUTTON_SIZE))
                .flex_none()
                .rounded(px(BUTTON_RADIUS))
                .border_1()
                .border_color(if ring {
                    calm.keyboard_border()
                } else {
                    transparent_black()
                })
                .when(ring, |button| button.shadow(calm.flush_focus()))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(AUTHOR_FONT_SIZE))
                .text_color(calm.muted_text)
                .hover(move |style| style.bg(wash).text_color(ink))
                .active(move |style| style.bg(active))
                .child("✕");
            let off = in_place(pressable(
                off,
                focus,
                pressing(cx, Workspace::toggle_note_signature),
            ));
            row.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(px(AUTHOR_FONT_SIZE))
                    .line_height(px(AUTHOR_LINE_HEIGHT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.muted_text)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(name),
            )
            .child(off)
        }
        SignatureMode::Unsigned => {
            let label: SharedString = t!("note.sign_as", name = name.as_ref()).into();
            let on = div()
                .id("note-signature-on")
                .debug_selector(|| "note-signature-on".to_string())
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(SIGNATURE_ROW_HEIGHT))
                .px(px(4.0))
                .mx(px(-4.0))
                .max_w_full()
                .min_w_0()
                .rounded(px(BUTTON_RADIUS))
                .border_1()
                .border_color(if ring {
                    calm.keyboard_border()
                } else {
                    transparent_black()
                })
                .when(ring, |button| button.shadow(calm.flush_focus()))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(AUTHOR_FONT_SIZE))
                .line_height(px(AUTHOR_LINE_HEIGHT))
                .font_weight(FontWeight::NORMAL)
                .text_color(calm.muted_text)
                .underline()
                .hover(move |style| style.bg(wash).text_color(ink))
                .active(move |style| style.bg(active))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label),
                );
            let on = in_place(pressable(
                on,
                focus,
                pressing(cx, Workspace::toggle_note_signature),
            ));
            row.child(on)
        }
    }
}

impl Workspace {
    pub(super) fn toggle_note_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_mut() else {
            return;
        };
        let NoteTarget::New { signature } = &mut editor.target else {
            return;
        };
        let next = signature.toggled();
        *signature = next;
        let input = editor.input.clone();
        if next == SignatureMode::Signed {
            let current = input.read(cx).value();
            self.enforce_note_length_limit(&current, window, cx);
        }
        input.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub(super) fn unsign_new_note(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_mut() else {
            return;
        };
        let NoteTarget::New { signature } = &mut editor.target else {
            return;
        };
        if *signature == SignatureMode::Signed {
            *signature = SignatureMode::Unsigned;
            cx.notify();
        }
    }

    pub(super) fn sync_note_editor_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.note_editor.as_ref() else {
            return;
        };
        if !editor.is_new() {
            return;
        }
        let input = editor.input.clone();
        if !editor.has_signature_row(cx) && editor.signature_focus.is_focused(window) {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
        if editor.is_new_signed(cx) {
            let current = input.read(cx).value();
            if !current.is_empty() {
                self.enforce_note_length_limit(&current, window, cx);
            }
        }
    }

    pub(super) fn on_note_editor_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.note_editor.as_ref() else {
            return;
        };
        if editor.dialog.is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let only_shift = modifiers.shift
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.function;
        if key == "tab"
            && only_shift
            && editor.has_signature_row(cx)
            && editor.input.focus_handle(cx).contains_focused(window, cx)
        {
            let focus = editor.signature_focus.clone();
            window.focus(&focus, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "tab"
            && !modifiers.modified()
            && editor.has_signature_row(cx)
            && editor.signature_focus.is_focused(window)
        {
            let input = editor.input.clone();
            input.update(cx, |state, cx| state.focus(window, cx));
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "backspace"
            && !modifiers.modified()
            && editor.is_new_signed(cx)
            && editor.input.focus_handle(cx).contains_focused(window, cx)
        {
            let input = editor.input.read(cx);
            if input.cursor() != 0 {
                return;
            }
            let before = input.value();
            if before.is_empty() {
                self.unsign_new_note(cx);
                cx.stop_propagation();
                return;
            }
            let (document, generation, sheet, cell) =
                (editor.document, editor.generation, editor.sheet, editor.cell);
            // Backspace deletes a selection that starts at 0; only an empty selection at 0 leaves
            // the text unchanged and unsigns the note.
            cx.spawn(async move |this, cx| {
                let update = this.update(cx, |this, cx| {
                    let unchanged = this.note_editor.as_ref().is_some_and(|editor| {
                        editor.document == document
                            && editor.generation == generation
                            && editor.sheet == sheet
                            && editor.cell == cell
                            && editor.dialog.is_none()
                            && editor.is_new_signed(cx)
                            && editor.input.read(cx).cursor() == 0
                            && editor.input.read(cx).value() == before
                    });
                    if unchanged {
                        this.unsign_new_note(cx);
                    }
                });
                if let Err(error) = update {
                    tracing::debug!(%error, "workspace closed before note backspace check");
                }
            })
            .detach();
        }
    }
}
