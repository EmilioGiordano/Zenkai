use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

use super::dialog_controls::{
    DESCRIBED_PADDING, OPTION_GAP, OPTION_HEIGHT, check_box, option_row, radio_circle,
};
use super::remove_duplicates_warning::toggled;
use crate::calm::{Calm, FieldMode, field_surface};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

pub(super) const TEXT_CONTRAST: f32 = 4.5;
// The step previews and the step 3 column list never render more than this many pieces:
// a hostile row could split into thousands.
pub(super) const MAX_SHOWN_COLUMNS: usize = 64;
pub(super) const FIELD_HEIGHT: f32 = 28.0;
pub(super) const ROW_HEIGHT: f32 = 24.0;
const LEGEND_GAP: f32 = 6.0;
const SECTION_PADDING: (f32, f32) = (10.0, 12.0);
const FOOTER_PADDING: f32 = 14.0;
const COLUMN_GAP: f32 = 24.0;
const HIGH_CONTRAST_COLUMN_GAP: f32 = 12.0;

// A section of options sits straight on the dialog; high contrast keeps its box.
pub(super) fn group_box(calm: &Calm) -> Div {
    if calm.high_contrast {
        v_flex()
            .px(rem_px(SECTION_PADDING.1))
            .py(rem_px(SECTION_PADDING.0))
            .border_1()
            .border_color(calm.hairline)
            .rounded_md()
    } else {
        v_flex()
    }
}

// The line between two stacked sections; high contrast has their boxes instead.
pub(super) fn section_divider(calm: &Calm) -> Option<Div> {
    (!calm.high_contrast).then(|| div().h(px(1.0)).w_full().flex_none().bg(calm.hairline))
}

// Two stacked groups of sections side by side: a hairline rule between them, or their boxes in
// high contrast.
pub(super) fn columns(calm: &Calm, left: Div, right: Div) -> Div {
    h_flex()
        .gap(rem_px(if calm.high_contrast {
            HIGH_CONTRAST_COLUMN_GAP
        } else {
            COLUMN_GAP
        }))
        .items_start()
        .child(left)
        .children((!calm.high_contrast).then(|| {
            div()
                .w(px(1.0))
                .self_stretch()
                .flex_none()
                .bg(calm.hairline)
        }))
        .child(right)
}

pub(super) fn lead(text: &'static str, calm: &Calm) -> Div {
    div()
        .text_sm()
        .line_height(rem_px(19.0))
        .text_color(calm.muted_text)
        .child(text)
}

pub(super) fn legend(text: &'static str, calm: &Calm) -> Div {
    div()
        .mb(rem_px(LEGEND_GAP))
        .text_xs()
        .line_height(rem_px(16.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(calm.muted_text)
        .child(text)
}

pub(super) fn text_field(
    label: &'static str,
    input: &Entity<InputState>,
    state: FieldState,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let focused = input.focus_handle(cx).is_focused(window);
    let invalid = state == FieldState::Invalid;
    let field = field_surface(
        div()
            .id(label)
            .min_w_0()
            .h(rem_px(FIELD_HEIGHT))
            .px(rem_px(8.0))
            .flex()
            .items_center(),
        &calm,
        if state == FieldState::Disabled {
            FieldMode::Disabled
        } else {
            FieldMode::of(focused, invalid)
        },
    );
    field.child(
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
        .min_h(rem_px(FIELD_HEIGHT + 2.0))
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
    let calm = Calm::of(cx);
    let focused = keyboard_focus(focus, window, cx);
    option_row(
        div()
            .id(id)
            .track_focus(focus)
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(toggled(checked))
            .flex()
            .items_center()
            .gap(rem_px(OPTION_GAP))
            .min_h(rem_px(OPTION_HEIGHT)),
        focused,
        &calm,
    )
    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.key.as_str() == "space" {
            window.dispatch_action(action(), cx);
            cx.stop_propagation();
        }
    })
    .child(check_box(checked, focused, &calm))
    .child(div().text_sm().text_color(calm.ink).child(label))
}

pub(super) fn radio_row(
    id: &'static str,
    focus: &FocusHandle,
    selected: bool,
    (label, description): (&'static str, &'static str),
    (window, cx): (&Window, &App),
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let focused = keyboard_focus(focus, window, cx);
    option_row(
        div()
            .id(id)
            .track_focus(focus)
            .role(Role::RadioButton)
            .aria_toggled(toggled(selected))
            .aria_description(description)
            .flex()
            .items_start()
            .gap(rem_px(OPTION_GAP))
            .py(rem_px(DESCRIBED_PADDING)),
        focused,
        &calm,
    )
    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.key.as_str() == "space" {
            window.dispatch_action(action(), cx);
            cx.stop_propagation();
        }
    })
    .child(
        div()
            .mt(rem_px(2.0))
            .child(radio_circle(selected, focused, &calm)),
    )
    .child(
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_sm()
                    .line_height(rem_px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(label),
            )
            .child(
                div()
                    .text_xs()
                    .line_height(rem_px(16.0))
                    .text_color(calm.muted_text)
                    .child(description),
            ),
    )
}

pub(super) fn plain_radio(
    id: &'static str,
    selected: bool,
    ring: bool,
    label: &'static str,
    calm: &Calm,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    option_row(
        div()
            .id(id)
            .debug_selector(|| id.to_string())
            .role(Role::RadioButton)
            .aria_toggled(toggled(selected))
            .flex()
            .items_center()
            .gap(rem_px(OPTION_GAP))
            .min_h(rem_px(OPTION_HEIGHT)),
        ring,
        calm,
    )
    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
    .child(radio_circle(selected, ring, calm))
    .child(div().text_sm().text_color(calm.ink).child(label))
}

pub(super) fn footer(calm: &Calm) -> Div {
    h_flex()
        .items_center()
        .gap_2()
        .pt(rem_px(FOOTER_PADDING))
        .border_t_1()
        .border_color(calm.hairline)
}
