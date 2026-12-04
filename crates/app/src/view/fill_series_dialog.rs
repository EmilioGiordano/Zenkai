use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::fill_series::{Dialog, Session, Warning};
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyFillSeries, CloseFillSeries, ConfirmFillSeries, FocusNextControl, FocusPreviousControl,
};
use crate::contrast::readable;
use crate::fill_series::{FocusTarget, Kind};
use crate::interface_scale::rem_px;

const DIALOG_WIDTH: f32 = 480.0;
const DIALOG_TOP: f32 = 96.0;
const SLOT_HEIGHT: f32 = 36.0;
const SLOT_LINE_HEIGHT: f32 = 17.0;
const TEXT_CONTRAST: f32 = 4.5;
const ICON_CONTRAST: f32 = 3.0;
const DIMMED_OPACITY: f32 = 0.45;
const WARNING_WIDTH: f32 = 420.0;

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
            Session::Idle | Session::Inspecting(_) => None,
        }
    }

    fn render_fill_series_entry(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        scrim(
            dialog_panel(theme)
                .id("fill-series-dialog")
                .debug_selector(|| "fill-series-dialog".to_string())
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
                .child(self.fill_series_columns(dialog, window, cx))
                .child(self.fill_series_slot(dialog, theme))
                .child(self.fill_series_footer(dialog, window, theme, cx)),
        )
        .into_any_element()
    }

    fn fill_series_columns(&self, dialog: &Dialog, window: &Window, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let unit_enabled = dialog.kind == Kind::Date;
        let fields_enabled = dialog.kind != Kind::AutoFill;
        let axis_group = group_box(
            t!("series.series_in"),
            None,
            theme,
            self.fill_series_axis_options(dialog, window, cx),
        );
        let kind_group = group_box(
            t!("series.type"),
            None,
            theme,
            self.fill_series_kind_options(dialog, window, cx),
        );
        let unit_group = group_box(
            t!("series.date_unit"),
            (!unit_enabled).then_some(t!("series.hint_unit")),
            theme,
            self.fill_series_unit_options(dialog, window, cx),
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
            .items_start()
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
                    .child(self.fill_series_text_row(
                        t!("series.step"),
                        &dialog.step,
                        fields_enabled,
                        matches!(dialog.refused_target, Some(FocusTarget::Step)),
                        window,
                        cx,
                    ))
                    .child(self.fill_series_text_row(
                        t!("series.stop"),
                        &dialog.stop,
                        fields_enabled,
                        matches!(dialog.refused_target, Some(FocusTarget::Stop)),
                        window,
                        cx,
                    )),
            )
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
        cx: &App,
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
                (window, theme, cx),
                || Box::new(CloseFillSeries),
            ))
            .child(dialog_button(
                ("fill-series-ok", "fill-series-ok-button"),
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, theme, cx),
                || Box::new(ApplyFillSeries),
            ))
    }

    fn render_fill_series_warning(
        &self,
        warning: &Warning,
        window: &Window,
        cx: &Context<Self>,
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
                    .child(t!("series.c_body")),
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
                    .child(t!("series.c_undo")),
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
                        (window, theme, cx),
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
                        (window, theme, cx),
                        || Box::new(ConfirmFillSeries),
                    )),
            );
        scrim(panel).into_any_element()
    }
}
