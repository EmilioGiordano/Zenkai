use gpui_kit::base::{Disableable, h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::paste_special_dialog::PasteSpecialDialog;
use super::remove_duplicates_warning::{radio_circle, toggled};
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyPasteSpecial, ClosePasteSpecial, FocusNextControl, FocusPreviousControl,
};
use crate::contrast::readable;
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;
use crate::internal_clip::special::Content;
use crate::paste_special::State;

const DIALOG_WIDTH: f32 = 400.0;
const DIALOG_TOP: f32 = 96.0;
const ROW_HEIGHT: f32 = 28.0;
const ROW_GAP: f32 = 12.0;
const ROW_PADDING: f32 = 8.0;
const TEXT_LINE_HEIGHT: f32 = 20.0;
const TEXT_CONTRAST: f32 = 4.5;
const UNAVAILABLE_OPACITY: f32 = 0.45;

fn label_of(content: Content) -> &'static str {
    match content {
        Content::All => t!("paste_special.all"),
        Content::Formulas => t!("paste_special.formulas"),
        Content::Values => t!("paste_special.values"),
        Content::Formats => t!("paste_special.formats"),
    }
}

impl Workspace {
    fn paste_special_option(
        &self,
        dialog: &PasteSpecialDialog,
        content: Content,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let label = label_of(content);
        let selected = dialog.state.choice().content == content;
        let offered = dialog.state.offers(content);
        let ring = selected && dialog.group_focus.is_focused(window);
        h_flex()
            .id(label)
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(toggled(selected))
            .self_start()
            .h(rem_px(ROW_HEIGHT))
            .gap(rem_px(ROW_GAP))
            .px(rem_px(ROW_PADDING))
            .rounded_sm()
            .text_sm()
            .text_color(theme.foreground)
            .when(ring, |row| row.shadow(focus_ring(theme)))
            .when(!offered, |row| {
                row.opacity(UNAVAILABLE_OPACITY)
                    .aria_description(t!("paste_special.cut_only_all"))
            })
            .when(offered, |row| {
                row.on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_paste_special(content, window, cx)
                }))
            })
            .child(radio_circle(selected, theme))
            .child(label)
    }

    pub(super) fn render_paste_special(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.paste_special.as_ref()?;
        let theme = cx.theme();
        let secondary = readable(
            theme.muted_foreground,
            theme.popover,
            theme.foreground,
            TEXT_CONTRAST,
        );
        let cut = dialog.state.is_cut();
        let options = v_flex()
            .id("paste-special-options")
            .key_context("PasteSpecialGroup")
            .track_focus(&dialog.group_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("paste_special.paste"))
            .children(
                State::contents()
                    .into_iter()
                    .map(|content| self.paste_special_option(dialog, content, window, cx)),
            );
        let group = v_flex()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .text_color(secondary)
                    .child(t!("paste_special.paste")),
            )
            .child(options);
        let transpose = div()
            .id("paste-special-transpose")
            .key_context("PasteSpecialTranspose")
            .track_focus(&dialog.transpose_focus)
            .self_start()
            .h(rem_px(ROW_HEIGHT))
            .flex()
            .items_center()
            .rounded_sm()
            .when(dialog.transpose_focus.is_focused(window), |row| {
                row.shadow(focus_ring(theme))
            })
            .child(
                Checkbox::new("paste-special-transpose-check")
                    .checked(dialog.state.is_transposed())
                    .label(t!("paste_special.transpose"))
                    .disabled(cut)
                    .tab_stop(false)
                    .focus_ring(false)
                    .on_click(cx.listener(|this, _: &bool, window, cx| {
                        this.click_paste_special_transpose(window, cx)
                    })),
            );
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                ("paste-special-cancel", "paste-special-cancel-button"),
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, theme),
                || Box::new(ClosePasteSpecial),
            ))
            .child(dialog_button(
                ("paste-special-ok", "paste-special-ok-button"),
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, theme),
                || Box::new(ApplyPasteSpecial),
            ));
        let panel = v_flex()
            .id("paste-special-dialog")
            .key_context("PasteSpecialDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(t!("paste_special.title"))
            .occlude()
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_paste_special_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_paste_special_focus(false, window, cx)
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .w(rem_px(DIALOG_WIDTH))
            .p_4()
            .gap_3()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("paste_special.title")),
            )
            .children(cut.then(|| {
                div()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .text_color(secondary)
                    .child(t!("paste_special.cut_only_all"))
            }))
            .child(group)
            .child(transpose)
            .child(footer);
        // The scrim keeps clicks and the wheel from reaching the sheet behind the dialog.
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
