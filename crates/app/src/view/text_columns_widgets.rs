use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, FocusableExt, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::remove_duplicates_warning::{radio_circle, toggled};
use crate::contrast::readable;
use crate::focus_ring::{focus_field, focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

pub(super) const TEXT_CONTRAST: f32 = 4.5;
// The step previews and the step 3 column list never render more than this many pieces:
// a hostile row could split into thousands.
pub(super) const MAX_SHOWN_COLUMNS: usize = 64;

pub(super) fn muted(theme: &Theme) -> Hsla {
    readable(
        theme.muted_foreground,
        theme.popover,
        theme.foreground,
        TEXT_CONTRAST,
    )
}

pub(super) fn field_row(
    label: &'static str,
    input: &Entity<InputState>,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let focused = input.focus_handle(cx).is_focused(window);
    h_flex()
        .items_center()
        .gap_2()
        .child(div().flex_none().text_sm().child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(rem_px(30.0))
                .px(rem_px(8.0))
                .flex()
                .items_center()
                .rounded_md()
                .border_1()
                .border_color(theme.muted_foreground)
                .bg(theme.popover)
                .when(focused, |field| focus_field(field, theme, cx))
                .child(
                    Input::new(input)
                        .px_0()
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .disabled(disabled)
                        .aria_label(label),
                ),
        )
}

pub(super) fn check_row(
    id: &'static str,
    focus: &FocusHandle,
    checked: bool,
    label: &'static str,
    window: &Window,
    cx: &App,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let theme = cx.theme();
    let focused = keyboard_focus(focus, window, cx);
    div()
        .id(id)
        .track_focus(focus)
        .flex()
        .items_center()
        .gap_2()
        .rounded_sm()
        .text_sm()
        .text_color(theme.foreground)
        .when(focused, |row| row.shadow(focus_ring(theme)))
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key.as_str() == "space" {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .child(
            Checkbox::new((id, 0usize))
                .checked(checked)
                .tab_stop(false)
                .focus_ring(false)
                .accessibility_label(label),
        )
        .child(label)
}

pub(super) fn radio_row(
    id: &'static str,
    focus: &FocusHandle,
    selected: bool,
    (label, description): (&'static str, &'static str),
    (window, theme, cx): (&Window, &Theme, &App),
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let focused = keyboard_focus(focus, window, cx);
    div()
        .id(id)
        .track_focus(focus)
        .role(Role::RadioButton)
        .aria_toggled(toggled(selected))
        .flex()
        .items_start()
        .gap_2()
        .py(rem_px(3.0))
        .rounded_sm()
        .text_sm()
        .text_color(theme.foreground)
        .when(focused, |row| row.shadow(focus_ring(theme)))
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key.as_str() == "space" {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .child(radio_circle(selected, theme))
        .child(
            v_flex()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .child(div().text_color(muted(theme)).text_xs().child(description)),
        )
}
