use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::Language;

use super::Workspace;
use super::goal_seek::{Entry, Session, Status};
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyGoalSeek, CloseGoalSeek, FocusNextControl, FocusPreviousControl, KeepGoalSeek,
};
use crate::contrast::readable;
use crate::focus_ring::focus_field;
use crate::goal_seek::{closest_text, headline, refusal_text};
use crate::interface_scale::rem_px;
use crate::line_size::Separator;

const DIALOG_WIDTH: f32 = 420.0;
const DIALOG_TOP: f32 = 96.0;
const FIELD_HEIGHT: f32 = 30.0;
const ENGLISH_LABEL_WIDTH: f32 = 132.0;
// `Para cambiar la celda:` measures about 150 px at 14 px.
const SPANISH_LABEL_WIDTH: f32 = 160.0;
// Three lines in every language, so nothing moves when a message appears.
const SLOT_HEIGHT: f32 = 51.0;
const SLOT_LINE_HEIGHT: f32 = 17.0;
const ENTRY_STOPS: usize = 5;
const STATUS_STOPS: usize = 2;
const TEXT_CONTRAST: f32 = 4.5;
const ICON_CONTRAST: f32 = 3.0;

fn label_width() -> f32 {
    match zenkai_i18n::active().language() {
        Language::English => ENGLISH_LABEL_WIDTH,
        Language::Spanish => SPANISH_LABEL_WIDTH,
    }
}

fn field_row(
    label: &'static str,
    input: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let focused = input.focus_handle(cx).is_focused(window);
    h_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(rem_px(label_width()))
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
                .border_color(theme.muted_foreground)
                .bg(theme.popover)
                .when(focused, |field| focus_field(field, theme, cx))
                .child(
                    Input::new(input)
                        .px_0()
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .aria_label(label),
                ),
        )
}

fn value_row(label: &'static str, value: String, theme: &Theme) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(
            div()
                .w(rem_px(label_width()))
                .flex_none()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().text_sm().child(value))
}

pub(super) fn dialog_panel(theme: &Theme) -> Div {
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

// The scrim keeps clicks and the wheel from reaching the sheet behind the dialog.
pub(super) fn scrim(panel: impl IntoElement) -> impl IntoElement {
    scrim_with_click(panel, |_, _, _| {})
}

// A left press on the scrim outside the panel reaches `on_press`; the panel stops its own presses.
pub(super) fn scrim_with_click(
    panel: impl IntoElement,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            on_press(event, window, cx);
            cx.stop_propagation();
        })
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

impl Workspace {
    pub(super) fn render_goal_seek(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match &self.goal_seek {
            Session::Entry(entry) => Some(self.render_goal_seek_entry(entry, window, cx)),
            Session::Status(status) => Some(self.render_goal_seek_status(status, window, cx)),
            Session::Solving(solving) => Some(
                div()
                    .id("goal-seek-solving")
                    .key_context("GoalSeekSolving")
                    .track_focus(&solving.focus)
                    .absolute()
                    .size_0()
                    .into_any_element(),
            ),
            Session::Idle => None,
        }
    }

    fn render_goal_seek_entry(
        &self,
        entry: &Entry,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let danger_text = readable(theme.danger, theme.popover, theme.foreground, TEXT_CONTRAST);
        let danger_icon = readable(theme.danger, theme.popover, theme.foreground, ICON_CONTRAST);
        let slot = h_flex()
            .id("goal-seek-slot")
            .h(rem_px(SLOT_HEIGHT))
            .flex_none()
            .overflow_hidden()
            .items_start()
            .gap(rem_px(7.0))
            .text_xs()
            .line_height(rem_px(SLOT_LINE_HEIGHT))
            .text_color(danger_text)
            .when(entry.refused.is_some(), |row| row.role(Role::Alert))
            .children(entry.refused.map(|_| {
                Icon::new(IconName::CircleX)
                    .size_3p5()
                    .flex_none()
                    .mt_0p5()
                    .text_color(danger_icon)
            }))
            .children(
                entry
                    .refused
                    .map(|refusal| div().flex_1().min_w_0().child(refusal_text(refusal))),
            );
        let footer = h_flex()
            .items_center()
            .justify_end()
            .gap_2()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                ("goal-seek-cancel", "goal-seek-cancel-button"),
                t!("button.cancel"),
                &entry.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(CloseGoalSeek),
            ))
            .child(dialog_button(
                ("goal-seek-ok", "goal-seek-ok-button"),
                t!("button.ok"),
                &entry.ok_focus,
                ButtonLook::Primary,
                (window, theme, cx),
                || Box::new(ApplyGoalSeek),
            ));
        let panel = dialog_panel(theme)
            .id("goal-seek-dialog")
            .key_context("GoalSeekDialog")
            .track_focus(&entry.focus)
            .role(Role::Dialog)
            .aria_label(t!("goal.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_goal_seek_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_goal_seek_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("goal.title")),
            )
            .child(field_row(t!("goal.set_cell"), &entry.set, window, cx))
            .child(field_row(t!("goal.to_value"), &entry.to, window, cx))
            .child(field_row(t!("goal.by_cell"), &entry.by, window, cx))
            .child(slot)
            .child(footer);
        scrim(panel).into_any_element()
    }

    fn render_goal_seek_status(
        &self,
        status: &Status,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let request = status.seek.checked.request;
        let found = status.end.found;
        let (icon, tone) = if found {
            (IconName::CircleCheck, theme.foreground)
        } else {
            (IconName::TriangleAlert, theme.warning)
        };
        let tone_text = readable(tone, theme.popover, theme.foreground, TEXT_CONTRAST);
        let tone_icon = readable(tone, theme.popover, theme.foreground, ICON_CONTRAST);
        let detail = closest_text(
            &status.end,
            request.target,
            request.change,
            &status.seek.original,
            Separator::of(zenkai_i18n::active().language()),
        );
        let footer = h_flex()
            .items_center()
            .justify_end()
            .gap_2()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                ("goal-seek-status-cancel", "goal-seek-status-cancel-button"),
                t!("button.cancel"),
                &status.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(CloseGoalSeek),
            ))
            .child(dialog_button(
                ("goal-seek-status-ok", "goal-seek-status-ok-button"),
                t!("button.ok"),
                &status.ok_focus,
                ButtonLook::Primary,
                (window, theme, cx),
                || Box::new(KeepGoalSeek),
            ));
        let panel = dialog_panel(theme)
            .id("goal-seek-status")
            .key_context("GoalSeekStatus")
            .track_focus(&status.focus)
            .role(Role::Dialog)
            .aria_label(t!("goal.status_title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_goal_seek_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_goal_seek_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("goal.status_title")),
            )
            .child(
                h_flex()
                    .id("goal-seek-headline")
                    .items_start()
                    .gap(rem_px(7.0))
                    .text_sm()
                    .text_color(tone_text)
                    .when(!found, |row| row.role(Role::Alert))
                    .child(
                        Icon::new(icon)
                            .size_4()
                            .flex_none()
                            .mt_0p5()
                            .text_color(tone_icon),
                    )
                    .child(div().flex_1().min_w_0().child(headline(found, request.set))),
            )
            .child(value_row(
                t!("goal.target"),
                status.seek.checked.target_text.clone(),
                theme,
            ))
            .child(value_row(
                t!("goal.current"),
                status.end.reached_text.clone(),
                theme,
            ))
            .children(detail.map(|text| {
                div()
                    .text_xs()
                    .line_height(rem_px(SLOT_LINE_HEIGHT))
                    .text_color(tone_text)
                    .child(text)
            }))
            .child(footer);
        scrim(panel).into_any_element()
    }

    pub(super) fn cycle_goal_seek_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (focus, stops) = match &self.goal_seek {
            Session::Entry(entry) => (entry.focus.clone(), ENTRY_STOPS),
            Session::Status(status) => (status.focus.clone(), STATUS_STOPS),
            Session::Idle | Session::Solving(_) => return,
        };
        crate::dialog_focus::cycle(&focus, stops, forward, window, cx);
    }
}
