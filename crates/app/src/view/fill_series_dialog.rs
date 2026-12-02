use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::fill_series::{Dialog, Session, Warning};
use super::remove_duplicates_warning::{radio_circle, toggled};
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyFillSeries, CloseFillSeries, ConfirmFillSeries, FocusNextControl, FocusPreviousControl,
};
use crate::contrast::readable;
use crate::fill_series::{Axis, FocusTarget, Kind, Unit, warning_body, warning_undo};
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;

const DIALOG_WIDTH: f32 = 468.0;
const DIALOG_TOP: f32 = 96.0;
const FIELD_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 96.0;
const SLOT_HEIGHT: f32 = 36.0;
const SLOT_LINE_HEIGHT: f32 = 17.0;
const TEXT_CONTRAST: f32 = 4.5;
const ICON_CONTRAST: f32 = 3.0;
const DIMMED_OPACITY: f32 = 0.45;
const WARNING_WIDTH: f32 = 420.0;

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

fn dialog_panel(theme: &Theme) -> Div {
    v_flex()
        .occlude()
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
}

fn scrim(panel: impl IntoElement) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .absolute()
                .top(rem_px(DIALOG_TOP))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(panel),
        )
}

fn group_box(
    legend: &'static str,
    hint: Option<&'static str>,
    theme: &Theme,
    content: impl IntoElement,
) -> Div {
    v_flex()
        .gap_1()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_xs()
                .text_color(readable(
                    theme.muted_foreground,
                    theme.popover,
                    theme.foreground,
                    TEXT_CONTRAST,
                ))
                .child(legend),
        )
        .child(content)
        .children(hint.map(|hint| div().text_xs().text_color(theme.foreground).child(hint)))
}

impl Workspace {
    pub(super) fn render_fill_series(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match &self.fill_series {
            Session::Entry(dialog) => Some(self.render_fill_series_entry(dialog, window, cx)),
            Session::Warning(warning) => Some(self.render_fill_series_warning(warning, window, cx)),
            Session::Planning(planning) => Some(
                div()
                    .id("fill-series-planning")
                    .key_context("FillSeriesPlanning")
                    .track_focus(&planning.focus)
                    .absolute()
                    .size_0()
                    .into_any_element(),
            ),
            Session::Running(running) => Some(
                div()
                    .id("fill-series-running")
                    .key_context("FillSeriesRunning")
                    .track_focus(&running.focus)
                    .absolute()
                    .size_0()
                    .into_any_element(),
            ),
            Session::Idle => None,
        }
    }

    fn fill_series_option(
        &self,
        option: FillOption,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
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

    fn render_fill_series_entry(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let unit_enabled = dialog.kind == Kind::Date;
        let fields_enabled = dialog.kind != Kind::AutoFill;
        let axis_ring = dialog.axis_focus.is_focused(window);
        let kind_ring = dialog.kind_focus.is_focused(window);
        let unit_ring = unit_enabled && dialog.unit_focus.is_focused(window);
        let axis_options =
            v_flex()
                .id("fill-series-axis-options")
                .key_context("FillSeriesAxis")
                .track_focus(&dialog.axis_focus)
                .role(Role::RadioGroup)
                .aria_label(t!("series.series_in"))
                .children([Axis::Rows, Axis::Columns].into_iter().enumerate().map(
                    |(index, axis)| {
                        self.fill_series_option(
                            FillOption {
                                id: ("fill-series-axis", index),
                                label: axis_label(axis),
                                selected: dialog.axis == axis,
                                ring: axis_ring,
                            },
                            theme,
                            window,
                            cx,
                            move |this, window, cx| this.pick_fill_axis(axis, window, cx),
                        )
                    },
                ));
        let kind_options = v_flex()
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
                        self.fill_series_option(
                            FillOption {
                                id: ("fill-series-kind", index),
                                label: kind_label(kind),
                                selected: dialog.kind == kind,
                                ring: kind_ring,
                            },
                            theme,
                            window,
                            cx,
                            move |this, window, cx| this.pick_fill_kind(kind, window, cx),
                        )
                    }),
            );
        let unit_options = v_flex()
            .id("fill-series-unit-options")
            .key_context("FillSeriesUnit")
            .when(unit_enabled, |options| {
                options.track_focus(&dialog.unit_focus)
            })
            .role(Role::RadioGroup)
            .aria_label(t!("series.date_unit"))
            .children(
                [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year]
                    .into_iter()
                    .enumerate()
                    .map(|(index, unit)| {
                        self.fill_series_option(
                            FillOption {
                                id: ("fill-series-unit", index),
                                label: unit_label(unit),
                                selected: dialog.unit == unit,
                                ring: unit_ring,
                            },
                            theme,
                            window,
                            cx,
                            move |this, window, cx| this.pick_fill_unit(unit, window, cx),
                        )
                    }),
            );
        scrim(
            dialog_panel(theme)
                .id("fill-series-dialog")
                .key_context("FillSeriesDialog")
                .track_focus(&dialog.focus)
                .role(Role::Dialog)
                .aria_label(t!("series.title"))
                .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                    this.cycle_fill_series_focus(true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                    this.cycle_fill_series_focus(false, window, cx)
                }))
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(t!("series.title")),
                )
                .child(self.fill_series_columns(
                    dialog,
                    axis_options,
                    kind_options,
                    unit_options,
                    unit_enabled,
                    fields_enabled,
                    window,
                    cx,
                ))
                .child(self.fill_series_slot(dialog, theme))
                .child(self.fill_series_footer(dialog, window, theme)),
        )
        .into_any_element()
    }

    fn fill_series_columns(
        &self,
        dialog: &Dialog,
        axis_options: impl IntoElement,
        kind_options: impl IntoElement,
        unit_options: impl IntoElement,
        unit_enabled: bool,
        fields_enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let axis_group = group_box(t!("series.series_in"), None, theme, axis_options);
        let kind_group = group_box(t!("series.type"), None, theme, kind_options);
        let unit_group = group_box(
            t!("series.date_unit"),
            (!unit_enabled).then_some(t!("series.hint_unit")),
            theme,
            unit_options,
        );
        let unit_group = if unit_enabled {
            unit_group.into_any_element()
        } else {
            div()
                .opacity(DIMMED_OPACITY)
                .child(unit_group)
                .into_any_element()
        };
        h_flex()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(axis_group)
                    .child(kind_group),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(unit_group)
                    .child(self.fill_series_step_row(dialog, fields_enabled, window, cx))
                    .child(self.fill_series_stop_row(dialog, fields_enabled, window, cx)),
            )
    }

    fn fill_series_step_row(
        &self,
        dialog: &Dialog,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.fill_series_text_row(
            t!("series.step"),
            &dialog.step,
            enabled,
            matches!(dialog.refused_target, Some(FocusTarget::Step)),
            window,
            cx,
        )
    }

    fn fill_series_stop_row(
        &self,
        dialog: &Dialog,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.fill_series_text_row(
            t!("series.stop"),
            &dialog.stop,
            enabled,
            matches!(dialog.refused_target, Some(FocusTarget::Stop)),
            window,
            cx,
        )
    }

    fn fill_series_text_row(
        &self,
        label: &'static str,
        input: &Entity<InputState>,
        enabled: bool,
        invalid: bool,
        window: &Window,
        cx: &mut Context<Self>,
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
                    .when(focused || invalid, |field| field.shadow(focus_ring(theme)))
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

    fn fill_series_slot(&self, dialog: &Dialog, theme: &Theme) -> impl IntoElement {
        let danger_text = readable(theme.danger, theme.popover, theme.foreground, TEXT_CONTRAST);
        let danger_icon = readable(theme.danger, theme.popover, theme.foreground, ICON_CONTRAST);
        h_flex()
            .id("fill-series-slot")
            .h(rem_px(SLOT_HEIGHT))
            .flex_none()
            .overflow_hidden()
            .items_start()
            .gap(rem_px(7.0))
            .text_xs()
            .line_height(rem_px(SLOT_LINE_HEIGHT))
            .text_color(danger_text)
            .when(dialog.refused.is_some(), |row| row.role(Role::Alert))
            .children(dialog.refused.is_some().then(|| {
                Icon::new(IconName::CircleX)
                    .size_3p5()
                    .flex_none()
                    .mt_0p5()
                    .text_color(danger_icon)
            }))
            .children(
                dialog
                    .refused
                    .clone()
                    .map(|message| div().flex_1().min_w_0().child(message)),
            )
    }

    fn fill_series_footer(
        &self,
        dialog: &Dialog,
        window: &Window,
        theme: &Theme,
    ) -> impl IntoElement {
        h_flex()
            .items_center()
            .justify_end()
            .gap_2()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                ("fill-series-cancel", "fill-series-cancel-button"),
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, theme),
                || Box::new(CloseFillSeries),
            ))
            .child(dialog_button(
                ("fill-series-ok", "fill-series-ok-button"),
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, theme),
                || Box::new(ApplyFillSeries),
            ))
    }

    fn render_fill_series_warning(
        &self,
        warning: &Warning,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let panel = v_flex()
            .id("fill-series-warning")
            .key_context("FillSeriesWarning")
            .track_focus(&warning.focus)
            .role(Role::AlertDialog)
            .aria_label(t!("series.title"))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_fill_series_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_fill_series_focus(false, window, cx)
            }))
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
                    .child(t!("series.title")),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(rem_px(20.0))
                    .child(warning_body()),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(rem_px(20.0))
                    .child(warning.count.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(warning_undo()),
            )
            .child(
                h_flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .mt(rem_px(2.0))
                    .py(rem_px(4.0))
                    .pr(rem_px(5.0))
                    .child(dialog_button(
                        (
                            "fill-series-warning-cancel",
                            "fill-series-warning-cancel-button",
                        ),
                        t!("button.cancel"),
                        &warning.cancel_focus,
                        ButtonLook::Standard,
                        (window, theme),
                        || Box::new(CloseFillSeries),
                    ))
                    .child(dialog_button(
                        (
                            "fill-series-warning-replace",
                            "fill-series-warning-replace-button",
                        ),
                        t!("button.replace"),
                        &warning.replace_focus,
                        ButtonLook::Primary,
                        (window, theme),
                        || Box::new(ConfirmFillSeries),
                    )),
            );
        scrim(panel).into_any_element()
    }
}
