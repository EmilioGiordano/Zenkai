use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::condfmt::{CondFmt, Dialog, PreviewNote};
use super::condfmt_clear::Alert;
use super::size_dialog::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyCondFmt, CloseCondFmt, ConfirmClearCondRules, FocusNextControl, FocusPreviousControl,
};
use crate::condfmt::{RuleKind, preset_name, rule_dialog_title};
use crate::interface_scale::rem_px;
use zenkai_engine::Preset;

const DIALOG_WIDTH: f32 = 420.0;
const DIALOG_TOP: f32 = 96.0;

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

fn field_row(label: &'static str, input: &Entity<InputState>) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_2()
        .child(div().w(rem_px(110.0)).flex_none().text_sm().child(label))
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

fn preview_line(dialog: &Dialog) -> String {
    match dialog.preview_note {
        PreviewNote::Live => {
            if dialog.preview.is_empty() {
                String::new()
            } else {
                t!(
                    "condfmt.applies_to",
                    range = dialog.selection[0].to_string()
                )
                .to_string()
            }
        }
        PreviewNote::TooMany => t!("condfmt.preview_too_many", count = 100_000).to_string(),
        PreviewNote::Unavailable => t!("condfmt.preview_unavailable").to_string(),
    }
}

fn preset_rows(current: Preset, theme: &Theme) -> impl IntoElement {
    v_flex().gap_1().children(Preset::ALL.iter().map(|preset| {
        let selected = *preset == current;
        h_flex()
            .gap_2()
            .items_center()
            .child(div().w(rem_px(16.0)).child(if selected { "•" } else { "" }))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(preset_name(*preset)),
            )
    }))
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

    fn render_condfmt_dialog(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let title = rule_dialog_title(dialog.kind);
        let preview = preview_line(dialog);
        let mut panel = v_flex()
            .id("condfmt-dialog")
            .key_context("CondFmtDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_condfmt_focus(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_condfmt_focus(false, window, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(rem_px(DIALOG_WIDTH))
            .p_4()
            .gap_3()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .child(div().text_lg().child(title))
            .child(div().text_sm().child(sentence(dialog.kind)))
            .child(div().text_xs().text_color(theme.muted_foreground).child(t!(
                "condfmt.applies_to",
                range = dialog.selection[0].to_string()
            )));
        match dialog.kind {
            RuleKind::Between => {
                panel = panel
                    .child(field_row(t!("condfmt.first_label"), &dialog.first))
                    .child(field_row(t!("condfmt.second_label"), &dialog.second));
            }
            RuleKind::Duplicates => {
                panel = panel.child(div().text_sm().child(if dialog.unique {
                    t!("condfmt.unique_option")
                } else {
                    t!("condfmt.duplicate_option")
                }));
            }
            RuleKind::TextContains => {
                panel = panel.child(field_row(t!("condfmt.text_label"), &dialog.first));
            }
            _ => {
                panel = panel.child(field_row(t!("condfmt.value_label"), &dialog.first));
            }
        }
        panel = panel
            .child(div().text_sm().child(t!("condfmt.preset_label")))
            .child(preset_rows(dialog.preset, theme))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!("condfmt.hint")),
            );
        if !preview.is_empty() {
            panel = panel.child(div().text_xs().child(preview));
        }
        if let Some(refused) = &dialog.refused {
            panel = panel.child(
                div()
                    .id("condfmt-refusal")
                    .role(Role::Alert)
                    .text_sm()
                    .text_color(theme.danger)
                    .child(refused.text.clone()),
            );
        }
        panel = panel.child(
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

    fn render_condfmt_alert(
        &self,
        alert: &Alert,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let total = alert.outlook.removed + alert.outlook.trimmed;
        let body = t!(
            "condfmt.clear_body",
            count = total,
            range = alert.selection[0].to_string()
        );
        let removed = t!("condfmt.clear_removed", count = alert.outlook.removed);
        let trimmed = t!("condfmt.clear_trimmed", count = alert.outlook.trimmed);
        let panel = v_flex()
            .id("condfmt-clear-alert")
            .key_context("CondFmtAlert")
            .track_focus(&alert.focus)
            .role(Role::Dialog)
            .aria_label(t!("condfmt.clear_title"))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(rem_px(DIALOG_WIDTH))
            .p_4()
            .gap_3()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .child(div().text_lg().child(t!("condfmt.clear_title")))
            .child(div().text_sm().child(body))
            .child(div().text_sm().child(format!("{removed}; {trimmed}.")))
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

    fn cycle_condfmt_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = 5;
        let focus = match &self.condfmt {
            CondFmt::Dialog(dialog) => dialog.focus.clone(),
            CondFmt::Alert(alert) => alert.focus.clone(),
            CondFmt::Idle | CondFmt::Adding(_) | CondFmt::Clearing(_) => return,
        };
        crate::dialog_focus::cycle(&focus, stops, forward, window, cx);
    }
}
