use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::SplitPlan;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button};
use super::goal_seek_dialog::{dialog_panel, scrim};
use super::text_columns::Wizard;
use super::text_columns_report::confirm_lines;
use super::text_columns_widgets::{
    FieldState, FieldWidth, TEXT_CONTRAST, check_row, field_row, footer, group_box, legend,
};
use crate::actions::{
    CloseTextToColumns, ConfirmTextToColumns, FocusNextControl, FocusPreviousControl,
    TextToColumnsAdvancedOk,
};
use crate::calm::Calm;
use crate::contrast::readable;
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_advanced(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(theme, cx);
        let panel = dialog_panel(&calm)
            .id("text-columns-advanced")
            .debug_selector(|| "text-columns-advanced".to_string())
            .key_context("TextColumnsAdvanced")
            .track_focus(&wizard.focus)
            .role(Role::Dialog)
            .aria_label(t!("ttc.adv.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_text_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_text_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("ttc.adv.title")),
            )
            .child(
                group_box(&calm)
                    .id("ttc-adv-separators")
                    .role(Role::Group)
                    .aria_label(t!("ttc.adv.separators"))
                    .child(legend(t!("ttc.adv.separators"), &calm))
                    .child(field_row(
                        t!("ttc.adv.decimal"),
                        &wizard.decimal_text,
                        (FieldWidth::Narrow, FieldState::Editable),
                        window,
                        cx,
                    ))
                    .child(field_row(
                        t!("ttc.adv.thousands"),
                        &wizard.thousands_text,
                        (FieldWidth::Narrow, FieldState::Editable),
                        window,
                        cx,
                    ))
                    .child(check_row(
                        "ttc-trailing",
                        &wizard.trailing_focus,
                        wizard.trailing_minus,
                        t!("ttc.adv.trailing"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsTrailing),
                    )),
            )
            .when_some(wizard.advanced_error.clone(), |advanced, error| {
                advanced.child(
                    h_flex()
                        .id("ttc-advanced-error")
                        .role(Role::Alert)
                        .gap(rem_px(7.0))
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .child(Icon::new(IconName::CircleX).size_3p5().flex_none().mt_0p5())
                        .child(div().flex_1().min_w_0().child(error)),
                )
            })
            .child(
                footer(&calm)
                    .justify_end()
                    .child(dialog_button(
                        ("ttc-adv-cancel", "ttc-adv-cancel-button"),
                        t!("button.cancel"),
                        &wizard.advanced_cancel_focus,
                        ButtonLook::Standard,
                        (window, theme, cx),
                        || Box::new(CloseTextToColumns),
                    ))
                    .child(dialog_button(
                        ("ttc-adv-ok", "ttc-adv-ok-button"),
                        t!("button.ok"),
                        &wizard.advanced_ok_focus,
                        ButtonLook::Primary,
                        (window, theme, cx),
                        || Box::new(TextToColumnsAdvancedOk),
                    )),
            );
        scrim(panel).into_any_element()
    }

    pub(super) fn render_text_confirm(
        &self,
        wizard: &Wizard,
        plan: &SplitPlan,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(theme, cx);
        let mut lines = v_flex().gap_1().text_sm();
        for line in confirm_lines(plan) {
            lines = lines.child(div().child(line));
        }
        let panel = dialog_panel(&calm)
            .id("text-columns-confirm")
            .debug_selector(|| "text-columns-confirm".to_string())
            .key_context("TextColumnsConfirm")
            .track_focus(&wizard.focus)
            .role(Role::AlertDialog)
            .aria_label(t!("ttc.replace.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_text_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_text_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(t!("ttc.replace.title")),
            )
            .child(lines)
            .child(
                footer(&calm)
                    .justify_end()
                    .child(dialog_button(
                        ("ttc-confirm-cancel", "ttc-confirm-cancel-button"),
                        t!("button.cancel"),
                        &wizard.confirm_cancel_focus,
                        ButtonLook::Standard,
                        (window, theme, cx),
                        || Box::new(CloseTextToColumns),
                    ))
                    .child(dialog_button(
                        ("ttc-confirm-ok", "ttc-confirm-ok-button"),
                        t!("button.ok"),
                        &wizard.confirm_ok_focus,
                        ButtonLook::Primary,
                        (window, theme, cx),
                        || Box::new(ConfirmTextToColumns),
                    )),
            );
        scrim(panel).into_any_element()
    }
}
