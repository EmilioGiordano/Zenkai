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
const OPTION_HEIGHT: f32 = 26.0;
pub(super) const FIELD_HEIGHT: f32 = 28.0;
pub(super) const ROW_HEIGHT: f32 = 24.0;

pub(super) fn muted(theme: &Theme) -> Hsla {
    readable(
        theme.muted_foreground,
        theme.popover,
        theme.foreground,
        TEXT_CONTRAST,
    )
}

pub(super) fn group_box(theme: &Theme) -> Div {
    v_flex()
        .px(rem_px(10.0))
        .py(rem_px(8.0))
        .border_1()
        .border_color(theme.border)
        .rounded_md()
}

pub(super) fn legend(text: &'static str, theme: &Theme) -> Div {
    div()
        .mb(rem_px(4.0))
        .text_xs()
        .text_color(muted(theme))
        .child(text)
}

// The label is what takes the focus ring, as in Excel; the control beside it stays plain.
fn label_chip(label: &'static str, ring: bool, bold: bool, theme: &Theme) -> Div {
    div()
        .self_start()
        .px(rem_px(3.0))
        .mx(rem_px(-3.0))
        .rounded_sm()
        .text_sm()
        .line_height(rem_px(20.0))
        .when(bold, |chip| chip.font_weight(FontWeight::SEMIBOLD))
        .when(ring, |chip| chip.shadow(focus_ring(theme)))
        .child(label)
}

pub(super) fn text_field(
    label: &'static str,
    input: &Entity<InputState>,
    state: FieldState,
    window: &Window,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let focused = input.focus_handle(cx).is_focused(window);
    div()
        .min_w_0()
        .h(rem_px(FIELD_HEIGHT))
        .px(rem_px(8.0))
        .flex()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(theme.muted_foreground)
        .bg(theme.popover)
        .when(focused && state != FieldState::Invalid, |field| {
            focus_field(field, theme, cx)
        })
        .when(state == FieldState::Invalid, |field| {
            field.border_color(theme.danger)
        })
        .child(
            Input::new(input)
                .px_0()
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .disabled(state == FieldState::Disabled)
                .aria_label(label.trim_end_matches(':')),
        )
}

pub(super) enum FieldWidth {
    Fill,
    Narrow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldState {
    Editable,
    Disabled,
    Invalid,
}

// A label and its field on one line: the field fills the rest, or sits at the right edge.
// An invalid field has a danger border; the message beside it is what says why.
pub(super) fn field_row(
    label: &'static str,
    input: &Entity<InputState>,
    (width, state): (FieldWidth, FieldState),
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let field = text_field(label, input, state, window, cx);
    h_flex()
        .items_center()
        .gap_2()
        .min_h(rem_px(OPTION_HEIGHT + 4.0))
        .child(match width {
            FieldWidth::Fill => div().flex_none().text_sm().child(label).into_any_element(),
            FieldWidth::Narrow => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .child(label)
                .into_any_element(),
        })
        .child(match width {
            FieldWidth::Fill => field.flex_1().into_any_element(),
            FieldWidth::Narrow => field.w(rem_px(56.0)).flex_none().into_any_element(),
        })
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
        .min_h(rem_px(OPTION_HEIGHT))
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
        .child(label_chip(label, focused, false, theme))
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
        .aria_description(description)
        .flex()
        .items_start()
        .gap_2()
        .py(rem_px(3.0))
        .text_color(theme.foreground)
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key.as_str() == "space" {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .child(div().mt(rem_px(2.0)).child(radio_circle(selected, theme)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(label_chip(label, focused, true, theme))
                .child(
                    div()
                        .text_xs()
                        .line_height(rem_px(17.0))
                        .text_color(muted(theme))
                        .child(description),
                ),
        )
}

// A radio whose label is all there is to it, in a group that is one Tab stop: the ring
// marks the picked one while the group has the keyboard focus.
pub(super) fn plain_radio(
    id: &'static str,
    selected: bool,
    ring: bool,
    label: &'static str,
    theme: &Theme,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_string())
        .role(Role::RadioButton)
        .aria_toggled(toggled(selected))
        .flex()
        .items_center()
        .gap_2()
        .min_h(rem_px(OPTION_HEIGHT))
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
        .child(radio_circle(selected, theme))
        .child(label_chip(label, ring, false, theme))
}

pub(super) fn footer(theme: &Theme) -> Div {
    h_flex()
        .items_center()
        .gap_2()
        .mt(rem_px(4.0))
        .pt(rem_px(12.0))
        .border_t_1()
        .border_color(theme.border)
}
