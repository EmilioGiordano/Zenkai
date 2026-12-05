use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::condfmt::{CondFmt, Dialog, PreviewNote};
use super::condfmt_clear::Alert;
use super::condfmt_combo::Combo;
use super::dialog_button::{ButtonLook, dialog_button};
use super::dialog_controls::dialog_panel;
use super::text_columns_widgets::footer;
use crate::actions::{
    ApplyCondFmt, CloseCondFmt, ConfirmClearCondRules, FocusNextControl, FocusPreviousControl,
};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::condfmt::{RuleKind, other_rule_text, rule_dialog_title};
use crate::interface_scale::rem_px;

const DIALOG_WIDTH: f32 = 420.0;
const DIALOG_TOP: f32 = 96.0;
const FIELD_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 110.0;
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
    let calm = Calm::of(cx);
    let focused = input.focus_handle(cx).is_focused(window);
    h_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(rem_px(LABEL_WIDTH))
                .flex_none()
                .text_sm()
                .text_color(calm.ink)
                .child(label),
        )
        .child(
            field_surface(
                div()
                    .id(label)
                    .flex_1()
                    .min_w_0()
                    .h(rem_px(FIELD_HEIGHT))
                    .px(rem_px(8.0))
                    .flex()
                    .items_center(),
                &calm,
                FieldMode::of(focused, false),
            )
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
            CondFmt::Idle | CondFmt::Reading(_) | CondFmt::Working(_) => None,
        }
    }

    fn render_condfmt_dialog(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let title = rule_dialog_title(dialog.kind);
        let mut panel = dialog_panel(&calm, DIALOG_WIDTH)
            .id("condfmt-dialog")
            .key_context("CondFmtDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(title)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| this.close_condfmt_list(cx)),
            )
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_condfmt_focus(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_condfmt_focus(false, window, cx);
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(title),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(calm.ink)
                    .child(sentence(dialog.kind)),
            )
            .child(div().text_xs().text_color(calm.muted_text).child(t!(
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
            RuleKind::Duplicates => {
                panel.child(self.condfmt_combo(Combo::Repeats, dialog, window, cx))
            }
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
            .child(self.condfmt_combo(Combo::Presets, dialog, window, cx))
            .child(
                div()
                    .text_xs()
                    .text_color(calm.muted_text)
                    .child(t!("condfmt.hint")),
            )
            .children(
                note_line(dialog)
                    .map(|note| div().text_xs().text_color(calm.muted_text).child(note)),
            )
            .children(dialog.refused.as_ref().map(|refused| {
                div()
                    .id("condfmt-refusal")
                    .role(Role::Alert)
                    .text_sm()
                    .text_color(calm.danger_text)
                    .child(refused.clone())
            }))
            .child(
                footer(&calm)
                    .justify_end()
                    .child(dialog_button(
                        "condfmt-cancel",
                        t!("button.cancel"),
                        &dialog.cancel_focus,
                        ButtonLook::Standard,
                        (window, cx),
                        || Box::new(CloseCondFmt),
                    ))
                    .child(dialog_button(
                        "condfmt-ok",
                        t!("button.ok"),
                        &dialog.ok_focus,
                        ButtonLook::Primary,
                        (window, cx),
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
        let calm = Calm::of(cx);
        let total = alert.outlook.removed + alert.outlook.trimmed;
        let panel = dialog_panel(&calm, DIALOG_WIDTH)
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
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(t!("condfmt.clear_title")),
            )
            .child(div().text_sm().text_color(calm.ink).child(t!(
                "condfmt.clear_body",
                count = total,
                range = alert.selection[0].to_string()
            )))
            .child(
                v_flex()
                    .text_sm()
                    .text_color(calm.muted_text)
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
                footer(&calm)
                    .justify_end()
                    .child(dialog_button(
                        "condfmt-clear-cancel",
                        t!("button.cancel"),
                        &alert.cancel_focus,
                        ButtonLook::Standard,
                        (window, cx),
                        || Box::new(CloseCondFmt),
                    ))
                    .child(dialog_button(
                        "condfmt-clear-ok",
                        t!("button.ok"),
                        &alert.ok_focus,
                        ButtonLook::Primary,
                        (window, cx),
                        || Box::new(ConfirmClearCondRules),
                    )),
            );
        dialog_overlay(panel)
    }

    fn cycle_condfmt_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (focus, stops) = match &self.condfmt {
            CondFmt::Dialog(dialog) => (dialog.focus.clone(), dialog_stops(dialog.kind)),
            CondFmt::Alert(alert) => (alert.focus.clone(), ALERT_STOPS),
            CondFmt::Idle | CondFmt::Reading(_) | CondFmt::Working(_) => return,
        };
        self.close_condfmt_list(cx);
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
