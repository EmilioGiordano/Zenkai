use gpui_kit::base::{Disableable, h_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, FocusableExt, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button};
use super::goal_seek_dialog::{dialog_panel, scrim_with_click};
use super::text_columns::{Phase, Session, Step, Wizard};
use super::text_columns_widgets::footer;
use crate::actions::{
    CloseTextToColumns, FocusNextControl, FocusPreviousControl, TextToColumnsAdvanced,
    TextToColumnsBack, TextToColumnsFinish, TextToColumnsNext,
};
use crate::calm::Calm;
use crate::dialog_focus;
use crate::interface_scale::rem_px;

const WIZARD_WIDTH: f32 = 520.0;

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
        let calm = Calm::of(theme, cx);
        let inert = wizard.phase == Phase::Scanning
            || wizard.phase == Phase::Confirming
            || wizard.advanced_open;
        let body: AnyElement = match wizard.step {
            Step::One => self.render_text_step_one(wizard, window, cx),
            Step::Two => self.render_text_step_two(wizard, window, cx),
            Step::Three => self.render_text_step_three(wizard, window, cx),
        };
        let footer = self.render_text_footer(wizard, window, cx);
        let panel = dialog_panel(&calm)
            .w(rem_px(WIZARD_WIDTH))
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
                h_flex()
                    .items_baseline()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(t!("ttc.title")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .whitespace_nowrap()
                            .text_color(calm.muted_text)
                            .child(wizard.step_text()),
                    ),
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
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.open_list = None;
        if wizard.phase == Phase::Scanning {
            window.focus(&wizard.focus.clone(), cx);
            return;
        }
        dialog_focus::cycle(&wizard.focus, wizard.stops(), forward, window, cx);
    }

    fn render_text_footer(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(theme, cx);
        let last = wizard.step == Step::Three;
        footer(&calm)
            .when(last, |footer| {
                footer.child(dialog_button(
                    ("ttc-advanced", "ttc-advanced-button"),
                    t!("ttc.advanced"),
                    &wizard.advanced_focus,
                    ButtonLook::Standard,
                    (window, theme, cx),
                    || Box::new(TextToColumnsAdvanced),
                ))
            })
            .child(div().flex_1())
            .child(dialog_button(
                ("ttc-cancel", "ttc-cancel-button"),
                t!("button.cancel"),
                &wizard.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(CloseTextToColumns),
            ))
            .child(step_button(
                ("ttc-back", "ttc-back-button"),
                (t!("ttc.back"), wizard.step != Step::One),
                &wizard.back_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(TextToColumnsBack),
            ))
            .child(step_button(
                ("ttc-next", "ttc-next-button"),
                (t!("ttc.next"), !last),
                &wizard.next_focus,
                ButtonLook::Primary,
                (window, theme, cx),
                || Box::new(TextToColumnsNext),
            ))
            .child(dialog_button(
                ("ttc-finish", "ttc-finish-button"),
                t!("ttc.finish"),
                &wizard.finish_focus,
                if last {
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

// Back on the first step and Next on the last stay on screen, plain and disabled, so the
// buttons do not move between steps and a screen reader hears that they do nothing.
fn step_button(
    (id, button_id): (&'static str, &'static str),
    (label, enabled): (&'static str, bool),
    focus: &FocusHandle,
    look: ButtonLook,
    (window, theme, cx): (&Window, &Theme, &App),
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    if enabled {
        return dialog_button(
            (id, button_id),
            label,
            focus,
            look,
            (window, theme, cx),
            action,
        );
    }
    div().id(id).rounded_md().child(
        Button::new(button_id)
            .label(label)
            .disabled(true)
            .tab_stop(false)
            .focus_ring(false),
    )
}
