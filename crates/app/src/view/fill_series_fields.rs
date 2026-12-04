use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::fill_series::Dialog;
use super::remove_duplicates_warning::{radio_circle, toggled};
use crate::fill_series::{Axis, Kind, Unit};
use crate::focus_ring::{focus_field, focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

const FIELD_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 96.0;

struct FillOption {
    id: (&'static str, usize),
    label: &'static str,
    selected: bool,
    ring: bool,
}

fn axis_label(axis: Axis) -> &'static str {
    match axis {
        Axis::Rows => t!("series.rows"),
        Axis::Columns => t!("series.columns"),
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Linear => t!("series.linear"),
        Kind::Growth => t!("series.growth"),
        Kind::Date => t!("series.date"),
        Kind::AutoFill => t!("series.autofill"),
    }
}

fn unit_label(unit: Unit) -> &'static str {
    match unit {
        Unit::Day => t!("series.day"),
        Unit::Weekday => t!("series.weekday"),
        Unit::Month => t!("series.month"),
        Unit::Year => t!("series.year"),
    }
}

impl Workspace {
    fn fill_series_option(
        &self,
        option: FillOption,
        theme: &Theme,
        cx: &Context<Self>,
        pick: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        h_flex()
            .id(option.id)
            .role(Role::RadioButton)
            .aria_label(option.label)
            .aria_toggled(toggled(option.selected))
            .h(rem_px(26.0))
            .items_center()
            .gap_2()
            .px_1p5()
            .rounded_sm()
            .text_sm()
            .when(option.ring && option.selected, |row| {
                row.shadow(focus_ring(theme))
            })
            .on_click(cx.listener(move |this, _, window, cx| pick(this, window, cx)))
            .child(radio_circle(option.selected, theme))
            .child(option.label)
    }

    pub(super) fn fill_series_axis_options(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let ring = keyboard_focus(&dialog.axis_focus, window, cx);
        v_flex()
            .id("fill-series-axis-options")
            .key_context("FillSeriesAxis")
            .track_focus(&dialog.axis_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("series.series_in"))
            .children(
                [Axis::Rows, Axis::Columns]
                    .into_iter()
                    .enumerate()
                    .map(|(index, axis)| {
                        let option = FillOption {
                            id: ("fill-series-axis", index),
                            label: axis_label(axis),
                            selected: dialog.axis == axis,
                            ring,
                        };
                        self.fill_series_option(option, theme, cx, move |this, window, cx| {
                            this.pick_fill_axis(axis, window, cx)
                        })
                    }),
            )
    }

    pub(super) fn fill_series_kind_options(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let ring = keyboard_focus(&dialog.kind_focus, window, cx);
        v_flex()
            .id("fill-series-kind-options")
            .key_context("FillSeriesKind")
            .track_focus(&dialog.kind_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("series.type"))
            .children(
                [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill]
                    .into_iter()
                    .enumerate()
                    .map(|(index, kind)| {
                        let option = FillOption {
                            id: ("fill-series-kind", index),
                            label: kind_label(kind),
                            selected: dialog.kind == kind,
                            ring,
                        };
                        self.fill_series_option(option, theme, cx, move |this, window, cx| {
                            this.pick_fill_kind(kind, window, cx)
                        })
                    }),
            )
    }

    pub(super) fn fill_series_unit_options(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let enabled = dialog.kind == Kind::Date;
        let ring = enabled && keyboard_focus(&dialog.unit_focus, window, cx);
        v_flex()
            .id("fill-series-unit-options")
            .key_context("FillSeriesUnit")
            .when(enabled, |options| options.track_focus(&dialog.unit_focus))
            .role(Role::RadioGroup)
            .aria_label(t!("series.date_unit"))
            .children(
                [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year]
                    .into_iter()
                    .enumerate()
                    .map(|(index, unit)| {
                        let option = FillOption {
                            id: ("fill-series-unit", index),
                            label: unit_label(unit),
                            selected: dialog.unit == unit,
                            ring,
                        };
                        self.fill_series_option(option, theme, cx, move |this, _, cx| {
                            this.pick_fill_unit(unit, cx)
                        })
                    }),
            )
    }

    pub(super) fn fill_series_text_row(
        &self,
        label: &'static str,
        input: &Entity<InputState>,
        enabled: bool,
        invalid: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        if !enabled {
            return h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(rem_px(LABEL_WIDTH))
                        .flex_none()
                        .text_sm()
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(rem_px(FIELD_HEIGHT))
                        .px(rem_px(8.0))
                        .flex()
                        .items_center()
                        .rounded_md()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(t!("series.not_used")),
                )
                .into_any_element();
        }
        let focused = input.focus_handle(cx).is_focused(window);
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(rem_px(LABEL_WIDTH))
                    .flex_none()
                    .text_sm()
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(rem_px(FIELD_HEIGHT))
                    .px(rem_px(8.0))
                    .flex()
                    .items_center()
                    .rounded_md()
                    .border_1()
                    .border_color(if invalid {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    })
                    .bg(theme.popover)
                    .when(focused && !invalid, |field| focus_field(field, theme, cx))
                    .child(
                        Input::new(input)
                            .px_0()
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .aria_label(label),
                    ),
            )
            .into_any_element()
    }
}
