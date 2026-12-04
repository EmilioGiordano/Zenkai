use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;
use zenkai_engine::{Loss, Operation};
use zenkai_i18n::t;

use super::dialog_button::{ButtonLook, dialog_button};
use super::notice_card::severity_icon;
use super::paste_special_run::{PasteRun, Stage};
use super::{Severity, Workspace};
use crate::actions::{
    ClosePasteSpecialWarning, ConfirmPasteSpecialWarning, FocusNextControl, FocusPreviousControl,
};
use crate::contrast::readable;
use crate::interface_scale::rem_px;
use crate::internal_clip::special::Content;

const WARNING_WIDTH: f32 = 440.0;
const WARNING_TOP: f32 = 96.0;
const TEXT_LINE_HEIGHT: f32 = 20.0;
const TEXT_CONTRAST: f32 = 4.5;

fn content_label(content: Content) -> &'static str {
    match content {
        Content::All => t!("paste_special.all"),
        Content::Formulas => t!("paste_special.formulas"),
        Content::Values => t!("paste_special.values"),
        Content::Formats => t!("paste_special.formats"),
    }
}

// The first cells named and, past that, how many more there are.
fn cells_text(loss: &Loss) -> String {
    let named = loss
        .first
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let more = loss.count.saturating_sub(loss.first.len() as u64);
    if more == 0 {
        named
    } else {
        t!("paste_special.warn_cells_more", count = more, cells = named)
    }
}

fn row_text(loss: &Loss) -> String {
    t!(
        "paste_special.warn_row",
        count = loss.count,
        result = loss.result,
        cells = cells_text(loss)
    )
}

impl Workspace {
    fn paste_scope_text(&self, run: &PasteRun) -> String {
        let pasting = &run.pasting;
        let choice = pasting.state.choice();
        let source = pasting.clip.range;
        let target = pasting.target;
        let paste = content_label(choice.content);
        match choice.operation {
            Operation::Add => t!(
                "paste_special.warn_scope_add",
                source = source,
                target = target,
                paste = paste
            ),
            Operation::Subtract => t!(
                "paste_special.warn_scope_subtract",
                source = source,
                target = target,
                paste = paste
            ),
            Operation::Multiply => t!(
                "paste_special.warn_scope_multiply",
                source = source,
                target = target,
                paste = paste
            ),
            Operation::Divide | Operation::None => t!(
                "paste_special.warn_scope_divide",
                source = source,
                target = target,
                paste = paste
            ),
        }
    }

    pub(super) fn render_paste_warning(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let run = self.paste_run.as_ref()?;
        let Stage::Alert(alert) = &run.stage else {
            return None;
        };
        let theme = cx.theme();
        let secondary = readable(
            theme.muted_foreground,
            theme.popover,
            theme.foreground,
            TEXT_CONTRAST,
        );
        let (icon, color) = severity_icon(Severity::Warning, theme);
        let scope = self.paste_scope_text(run);
        let rows = alert.losses.iter().map(|loss| {
            h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .line_height(rem_px(TEXT_LINE_HEIGHT))
                .child(Icon::new(icon.clone()).text_color(color))
                .child(row_text(loss))
        });
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                ("paste-warning-cancel", "paste-warning-cancel-button"),
                t!("button.cancel"),
                &alert.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(ClosePasteSpecialWarning),
            ))
            .child(dialog_button(
                ("paste-warning-continue", "paste-warning-continue-button"),
                t!("button.continue"),
                &alert.continue_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(ConfirmPasteSpecialWarning),
            ));
        let panel = v_flex()
            .id("paste-special-warning")
            .key_context("PasteSpecialWarning")
            .track_focus(&alert.focus)
            .role(Role::AlertDialog)
            .aria_label(t!("paste_special.warn_title"))
            .aria_description(scope.clone())
            .occlude()
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_paste_warning_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_paste_warning_focus(false, window, cx)
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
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
                    .child(t!("paste_special.warn_title")),
            )
            .child(
                div()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .text_color(secondary)
                    .child(scope),
            )
            .children(rows)
            .child(
                div()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .child(t!("paste_special.warn_question")),
            )
            .child(footer);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .absolute()
                        .top(rem_px(WARNING_TOP))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(panel),
                ),
        )
    }
}
