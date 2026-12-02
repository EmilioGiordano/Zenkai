use gpui_kit::base::h_flex;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, FocusableExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::goal_seek_dialog::{dialog_panel, scrim};
use super::size_dialog::{ButtonLook, dialog_button};
use super::text_columns::{Phase, Session, Step, Wizard};
use super::{Workspace, activates_button};
use crate::actions::{
    CloseTextToColumns, FocusNextControl, FocusPreviousControl, TextToColumnsBack,
    TextToColumnsFinish, TextToColumnsNext,
};
use crate::dialog_focus;
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_columns(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Session::Open(wizard) = &self.text_columns else {
            return None;
        };
        let mut root = div().child(self.render_text_wizard(wizard, window, cx));
        if wizard.advanced_open {
            root = root.child(self.render_text_advanced(wizard, window, cx));
        }
        if wizard.phase == Phase::Confirming {
            if let Some(plan) = &wizard.plan {
                root = root.child(self.render_text_confirm(wizard, plan, window, cx));
            }
        }
        Some(root.into_any_element())
    }

    fn render_text_wizard(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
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
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() != "enter" {
                    return;
                }
                let Session::Open(wizard) = &this.text_columns else {
                    return;
                };
                if wizard.other.focus_handle(cx).is_focused(window)
                    || wizard.destination_text.focus_handle(cx).is_focused(window)
                {
                    return;
                }
                match wizard.step {
                    Step::One | Step::Two => this.text_next(window, cx),
                    Step::Three => this.text_finish(window, cx),
                }
                cx.stop_propagation();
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
        let mut root = div().child(scrim(panel));
        if inert {
            root = root.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_scroll_wheel(|_, _, cx| cx.stop_propagation()),
            );
        }
        root.into_any_element()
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
                (window, theme),
                || Box::new(CloseTextToColumns),
            ))
            .child(
                div()
                    .id("ttc-back-wrap")
                    .when(back_enabled, |wrapper| {
                        wrapper.track_focus(&wizard.back_focus)
                    })
                    .rounded_md()
                    .when(wizard.back_focus.is_focused(window), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .when(!back_enabled, |wrapper| wrapper.opacity(0.45))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(TextToColumnsBack), cx)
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
                    .when(wizard.next_focus.is_focused(window), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .when(next_dimmed, |wrapper| wrapper.opacity(0.45))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(TextToColumnsNext), cx)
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
                (window, theme),
                || Box::new(TextToColumnsFinish),
            ))
            .into_any_element()
    }
}
