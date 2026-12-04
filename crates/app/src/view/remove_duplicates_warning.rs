use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::remove_duplicates::{Choice, Warning};
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    CloseRemoveDuplicates, ConfirmDuplicateWarning, FocusNextControl, FocusPreviousControl,
};
use crate::contrast::readable;
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

const WARNING_WIDTH: f32 = 420.0;
const WARNING_TOP: f32 = 96.0;
// Three lines in both languages.
const BODY_HEIGHT: f32 = 60.0;
const TEXT_LINE_HEIGHT: f32 = 20.0;
const RADIO_ROW_HEIGHT: f32 = 28.0;
const RADIO_GAP: f32 = 12.0;
const RADIO_PADDING: f32 = 8.0;
const RADIO_SIZE: f32 = 16.0;
const RADIO_DOT_SIZE: f32 = 8.0;
const TEXT_CONTRAST: f32 = 4.5;

pub(super) fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

pub(super) fn radio_circle(selected: bool, theme: &Theme) -> Div {
    div()
        .size(rem_px(RADIO_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(if selected {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .when(selected, |circle| {
            circle.child(
                div()
                    .size(rem_px(RADIO_DOT_SIZE))
                    .rounded_full()
                    .bg(theme.primary),
            )
        })
}

impl Workspace {
    fn duplicate_radio(
        &self,
        warning: &Warning,
        choice: Choice,
        label: &'static str,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let selected = warning.choice == choice;
        let ring = selected && keyboard_focus(&warning.choices_focus, window, cx);
        h_flex()
            .id(label)
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(toggled(selected))
            .self_start()
            .h(rem_px(RADIO_ROW_HEIGHT))
            .gap(rem_px(RADIO_GAP))
            .px(rem_px(RADIO_PADDING))
            .rounded_sm()
            .text_sm()
            .text_color(theme.foreground)
            .when(ring, |row| row.shadow(focus_ring(theme)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_duplicate_choice(choice, window, cx)
            }))
            .child(radio_circle(selected, theme))
            .child(label)
    }

    pub(super) fn render_duplicates_warning(
        &self,
        warning: &Warning,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let question = readable(
            theme.muted_foreground,
            theme.popover,
            theme.foreground,
            TEXT_CONTRAST,
        );
        let choices = v_flex()
            .id("duplicates-choices")
            .key_context("RemoveDuplicatesChoices")
            .track_focus(&warning.choices_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("dedupe.warning.question"))
            .child(self.duplicate_radio(
                warning,
                Choice::Expand,
                t!("dedupe.warning.expand"),
                window,
                cx,
            ))
            .child(self.duplicate_radio(
                warning,
                Choice::Continue,
                t!("dedupe.warning.continue"),
                window,
                cx,
            ));
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                (
                    "duplicates-warning-cancel",
                    "duplicates-warning-cancel-button",
                ),
                t!("button.cancel"),
                &warning.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(CloseRemoveDuplicates),
            ))
            .child(dialog_button(
                (
                    "duplicates-warning-confirm",
                    "duplicates-warning-confirm-button",
                ),
                t!("dedupe.warning.confirm"),
                &warning.confirm_focus,
                ButtonLook::Primary,
                (window, theme, cx),
                || Box::new(ConfirmDuplicateWarning),
            ));
        let panel = v_flex()
            .id("duplicates-warning")
            .key_context("RemoveDuplicatesWarning")
            .track_focus(&warning.focus)
            .role(Role::Dialog)
            .aria_label(t!("dedupe.warning.title"))
            .occlude()
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_duplicates_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_duplicates_focus(false, window, cx)
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .w(rem_px(WARNING_WIDTH))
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
                    .child(t!("dedupe.warning.title")),
            )
            .child(
                div()
                    .h(rem_px(BODY_HEIGHT))
                    .flex_none()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .child(t!("dedupe.warning.body")),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(question)
                    .child(t!("dedupe.warning.question")),
            )
            .child(choices)
            .child(footer);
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
                    .top(rem_px(WARNING_TOP))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(panel),
            )
    }
}
