use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Preset;
use zenkai_i18n::t;

use super::Workspace;
use super::condfmt::{CondFmt, Dialog, PreviewNote};
use super::condfmt_clear::Alert;
use super::remove_duplicates_warning::{radio_circle, toggled};
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyCondFmt, CloseCondFmt, ConfirmClearCondRules, FocusNextControl, FocusPreviousControl,
};
use crate::condfmt::{RuleKind, other_rule_text, preset_name, rule_dialog_title};
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;

const DIALOG_WIDTH: f32 = 420.0;
const DIALOG_TOP: f32 = 96.0;
const FIELD_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 110.0;
const ROW_HEIGHT: f32 = 26.0;
const ALERT_STOPS: usize = 2;

fn sentence(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::GreaterThan => t!("condfmt.sentence_greater"),
        RuleKind::LessThan => t!("condfmt.sentence_less"),
        RuleKind::Between => t!("condfmt.sentence_between"),
        RuleKind::EqualTo => t!("condfmt.sentence_equal"),
        RuleKind::TextContains => t!("condfmt.sentence_text"),
        RuleKind::Duplicates => t!("condfmt.sentence_duplicates"),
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
                .border_color(theme.muted_foreground)
                .bg(theme.popover)
                .when(focused, |field| field.shadow(focus_ring(theme)))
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

fn note_line(dialog: &Dialog) -> Option<String> {
    match dialog.preview_note {
        PreviewNote::Live => None,
        PreviewNote::TooMany => Some(t!(
            "condfmt.preview_too_many",
            count = zenkai_engine::MAX_DUPLICATE_PREVIEW_CELLS
        )),
        PreviewNote::Unavailable => Some(t!("condfmt.preview_unavailable").to_string()),
    }
}

fn dialog_overlay(panel: impl IntoElement) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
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

impl Workspace {
    pub(super) fn render_condfmt(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match &self.condfmt {
            CondFmt::Dialog(dialog) => Some(
                self.render_condfmt_dialog(dialog, window, cx)
                    .into_any_element(),
            ),
            CondFmt::Alert(alert) => Some(
                self.render_condfmt_alert(alert, window, cx)
                    .into_any_element(),
            ),
            CondFmt::Idle | CondFmt::Adding(_) | CondFmt::Clearing(_) => None,
        }
    }

    fn preset_row(
        &self,
        (index, preset): (usize, Preset),
        dialog: &Dialog,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let selected = dialog.preset == preset;
        h_flex()
            .id(("condfmt-preset", index))
            .role(Role::ListBoxOption)
            .aria_label(preset_name(preset))
            .aria_selected(selected)
            .h(rem_px(ROW_HEIGHT))
            .px(rem_px(8.0))
            .gap_2()
            .items_center()
            .rounded_sm()
            .text_sm()
            .when(selected, |row| {
                row.bg(theme.accent).text_color(theme.accent_foreground)
            })
            .on_click(cx.listener(move |this, _, _, cx| this.pick_condfmt_preset(preset, cx)))
            .child(
                div()
                    .w(rem_px(12.0))
                    .flex_none()
                    .child(if selected { "\u{2022}" } else { "" }),
            )
            .child(preset_name(preset))
    }

    fn preset_list(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let rows: Vec<_> = Preset::ALL
            .into_iter()
            .enumerate()
            .map(|entry| self.preset_row(entry, dialog, cx))
            .collect();
        v_flex()
            .gap_1()
            .child(div().text_sm().child(t!("condfmt.preset_label")))
            .child(
                v_flex()
                    .id("condfmt-presets")
                    .key_context("CondFmtPresets")
                    .track_focus(&dialog.list_focus)
                    .role(Role::ListBox)
                    .aria_label(t!("condfmt.preset_label"))
                    .p_1()
                    .border_1()
                    .border_color(theme.muted_foreground)
                    .rounded_md()
                    .when(dialog.list_focus.is_focused(window), |list| {
                        list.shadow(focus_ring(theme))
                    })
                    .children(rows),
            )
    }

    fn repeats_choice(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let option = |unique: bool, label: &'static str| {
            let selected = dialog.unique == unique;
            h_flex()
                .id(label)
                .role(Role::RadioButton)
                .aria_label(label)
                .aria_toggled(toggled(selected))
                .h(rem_px(ROW_HEIGHT))
                .gap_2()
                .items_center()
                .text_sm()
                .on_click(cx.listener(move |this, _, _, cx| this.pick_condfmt_unique(unique, cx)))
                .child(radio_circle(selected, theme))
                .child(label)
        };
        let options = [
            option(false, t!("condfmt.duplicate_option")),
            option(true, t!("condfmt.unique_option")),
        ];
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(rem_px(LABEL_WIDTH))
                    .flex_none()
                    .text_sm()
                    .child(t!("condfmt.duplicates_label")),
            )
            .child(
                h_flex()
                    .id("condfmt-choice")
                    .key_context("CondFmtChoice")
                    .track_focus(&dialog.choice_focus)
                    .role(Role::RadioGroup)
                    .aria_label(t!("condfmt.duplicates_list"))
                    .gap_4()
                    .px_1()
                    .rounded_sm()
                    .when(dialog.choice_focus.is_focused(window), |group| {
                        group.shadow(focus_ring(theme))
                    })
                    .children(options),
            )
    }

    fn render_condfmt_dialog(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let title = rule_dialog_title(dialog.kind);
        let mut panel = dialog_panel(theme)
            .id("condfmt-dialog")
            .key_context("CondFmtDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(title)
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_condfmt_focus(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_condfmt_focus(false, window, cx);
            }))
            .child(div().text_lg().child(title))
            .child(div().text_sm().child(sentence(dialog.kind)))
            .child(div().text_xs().text_color(theme.muted_foreground).child(t!(
                "condfmt.applies_to",
                range = dialog.selection[0].to_string()
            )));
        panel = match dialog.kind {
            RuleKind::Between => panel
                .child(field_row(
                    t!("condfmt.first_label"),
                    &dialog.first,
                    window,
                    cx,
                ))
                .child(field_row(
                    t!("condfmt.second_label"),
                    &dialog.second,
                    window,
                    cx,
                )),
            RuleKind::Duplicates => panel.child(self.repeats_choice(dialog, window, cx)),
            RuleKind::TextContains => panel.child(field_row(
                t!("condfmt.text_label"),
                &dialog.first,
                window,
                cx,
            )),
            RuleKind::GreaterThan | RuleKind::LessThan | RuleKind::EqualTo => panel.child(
                field_row(t!("condfmt.value_label"), &dialog.first, window, cx),
            ),
        };
        let panel = panel
            .child(self.preset_list(dialog, window, cx))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!("condfmt.hint")),
            )
            .children(note_line(dialog).map(|note| {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note)
            }))
            .children(dialog.refused.as_ref().map(|refused| {
                div()
                    .id("condfmt-refusal")
                    .role(Role::Alert)
                    .text_sm()
                    .text_color(theme.danger)
                    .child(refused.clone())
            }))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(dialog_button(
                        ("condfmt-cancel", "condfmt-cancel-button"),
                        t!("button.cancel"),
                        &dialog.cancel_focus,
                        ButtonLook::Standard,
                        (window, theme),
                        || Box::new(CloseCondFmt),
                    ))
                    .child(dialog_button(
                        ("condfmt-ok", "condfmt-ok-button"),
                        t!("button.ok"),
                        &dialog.ok_focus,
                        ButtonLook::Primary,
                        (window, theme),
                        || Box::new(ApplyCondFmt),
                    )),
            );
        dialog_overlay(panel).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.point_condfmt_at(event.position, window, cx)
            }),
        )
    }

    fn render_condfmt_alert(
        &self,
        alert: &Alert,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let total = alert.outlook.removed + alert.outlook.trimmed;
        let panel = dialog_panel(theme)
            .id("condfmt-clear-alert")
            .key_context("CondFmtAlert")
            .track_focus(&alert.focus)
            .role(Role::AlertDialog)
            .aria_label(t!("condfmt.clear_title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_condfmt_focus(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_condfmt_focus(false, window, cx);
            }))
            .child(div().text_lg().child(t!("condfmt.clear_title")))
            .child(div().text_sm().child(t!(
                "condfmt.clear_body",
                count = total,
                range = alert.selection[0].to_string()
            )))
            .child(
                v_flex()
                    .text_sm()
                    .child(t!("condfmt.clear_removed", count = alert.outlook.removed))
                    .child(t!("condfmt.clear_trimmed", count = alert.outlook.trimmed))
                    .children(
                        alert
                            .outlook
                            .others
                            .iter()
                            .map(|(kind, count)| other_rule_text(*kind, *count)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(dialog_button(
                        ("condfmt-clear-cancel", "condfmt-clear-cancel-button"),
                        t!("button.cancel"),
                        &alert.cancel_focus,
                        ButtonLook::Standard,
                        (window, theme),
                        || Box::new(CloseCondFmt),
                    ))
                    .child(dialog_button(
                        ("condfmt-clear-ok", "condfmt-clear-ok-button"),
                        t!("button.ok"),
                        &alert.ok_focus,
                        ButtonLook::Primary,
                        (window, theme),
                        || Box::new(ConfirmClearCondRules),
                    )),
            );
        dialog_overlay(panel)
    }

    fn cycle_condfmt_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (focus, stops) = match &self.condfmt {
            CondFmt::Dialog(dialog) => (dialog.focus.clone(), dialog_stops(dialog.kind)),
            CondFmt::Alert(alert) => (alert.focus.clone(), ALERT_STOPS),
            CondFmt::Idle | CondFmt::Adding(_) | CondFmt::Clearing(_) => return,
        };
        crate::dialog_focus::cycle(&focus, stops, forward, window, cx);
    }
}

// Tab stops: the field or fields (the choice for Duplicate Values), the presets, Cancel, OK.
fn dialog_stops(kind: RuleKind) -> usize {
    match kind {
        RuleKind::Between => 5,
        _ => 4,
    }
}
