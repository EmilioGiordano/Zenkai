use gpui_kit::base::h_flex;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, FocusableExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::goal_seek_dialog::{dialog_panel, scrim_with_click};
use super::size_dialog::{ButtonLook, dialog_button};
use super::text_columns::{Phase, Session, Step, Wizard};
use super::{Workspace, activates_button};
use crate::actions::{
    CloseTextToColumns, FocusNextControl, FocusPreviousControl, TextToColumnsBack,
    TextToColumnsFinish, TextToColumnsNext,
};
use crate::dialog_focus;
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

impl Workspace {
    // Each layer is absolute and sized by the window, so none may sit inside a wrapper: a
    // wrapper has no size of its own and would put the layer below the window.
    pub(super) fn render_text_columns(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Session::Open(wizard) = &self.text_columns else {
            return Vec::new();
        };
        let mut layers = self.render_text_wizard(wizard, window, cx);
        if wizard.advanced_open {
            layers.push(self.render_text_advanced(wizard, window, cx));
        }
        if wizard.phase == Phase::Confirming
            && let Some(plan) = &wizard.plan
        {
            layers.push(self.render_text_confirm(wizard, plan, window, cx));
        }
        layers
    }

    fn render_text_wizard(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme();
        let inert = wizard.phase == Phase::Scanning
            || wizard.phase == Phase::Confirming
            || wizard.advanced_open;
        let body: AnyElement = match wizard.step {
            Step::One => self.render_text_step_one(wizard, window, cx),
            Step::Two => self.render_text_step_two(wizard, window, cx),
            Step::Three => self.render_text_step_three(wizard, window, cx),
        };
        let footer = self.render_text_footer(wizard, window, cx);
        let panel = dialog_panel(theme)
            .id("text-columns-dialog")
            .debug_selector(|| "text-columns-dialog".to_string())
            .key_context("TextColumnsWizard")
            .track_focus(&wizard.focus)
            .role(Role::Dialog)
            .aria_label(wizard.title())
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
                    .child(wizard.title()),
            )
            .child(body)
            .child(footer);
        let mut layers = vec![
            scrim_with_click(
                panel,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.text_pick_destination(event.position, window, cx)
                }),
            )
            .into_any_element(),
        ];
        if inert {
            layers.push(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                    .into_any_element(),
            );
        }
        layers
    }

    pub(super) fn cycle_text_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        dialog_focus::cycle(&wizard.focus, wizard.stops(), forward, window, cx);
    }

    fn render_text_footer(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let back_enabled = wizard.step != Step::One;
        let next_dimmed = wizard.step == Step::Three;
        h_flex()
            .items_center()
            .justify_end()
            .gap_2()
            .mt(rem_px(12.0))
            .child(dialog_button(
                ("ttc-cancel", "ttc-cancel-button"),
                t!("button.cancel"),
                &wizard.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(CloseTextToColumns),
            ))
            .child(
                div()
                    .id("ttc-back-wrap")
                    .when(back_enabled, |wrapper| {
                        wrapper.track_focus(&wizard.back_focus)
                    })
                    .rounded_md()
                    .when(keyboard_focus(&wizard.back_focus, window, cx), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .when(!back_enabled, |wrapper| wrapper.opacity(0.45))
                    .on_click(move |_, window, cx| {
                        if back_enabled {
                            window.dispatch_action(Box::new(TextToColumnsBack), cx)
                        }
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if back_enabled && activates_button(event) {
                            window.dispatch_action(Box::new(TextToColumnsBack), cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        Button::new("ttc-back-button")
                            .label(t!("ttc.back"))
                            .tab_stop(false)
                            .focus_ring(false),
                    ),
            )
            .child(
                div()
                    .id("ttc-next-wrap")
                    .when(!next_dimmed, |wrapper| {
                        wrapper.track_focus(&wizard.next_focus)
                    })
                    .rounded_md()
                    .when(keyboard_focus(&wizard.next_focus, window, cx), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .when(next_dimmed, |wrapper| wrapper.opacity(0.45))
                    .on_click(move |_, window, cx| {
                        if !next_dimmed {
                            window.dispatch_action(Box::new(TextToColumnsNext), cx)
                        }
                    })
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if !next_dimmed && activates_button(event) {
                            window.dispatch_action(Box::new(TextToColumnsNext), cx);
                            cx.stop_propagation();
                        }
                    })
                    .child(
                        Button::new("ttc-next-button")
                            .label(t!("ttc.next"))
                            .primary()
                            .tab_stop(false)
                            .focus_ring(false),
                    ),
            )
            .child(dialog_button(
                ("ttc-finish", "ttc-finish-button"),
                t!("ttc.finish"),
                &wizard.finish_focus,
                if wizard.step == Step::Three {
                    ButtonLook::Primary
                } else {
                    ButtonLook::Standard
                },
                (window, theme, cx),
                || Box::new(TextToColumnsFinish),
            ))
            .into_any_element()
    }
}
