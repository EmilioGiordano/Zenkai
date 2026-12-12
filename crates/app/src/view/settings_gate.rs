use gpui_kit::base::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::dialog_button::{ButtonLook, bar_button};
use super::{Severity, Workspace};
use crate::actions::{ApplyHeldSettings, KeepCurrentSettings};
use crate::agent_settings::{self, AgentConfig, HeldDecision};
use crate::calm::{Calm, Rule};
use crate::settings_window::info;

impl Workspace {
    pub(super) fn on_settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_bridge(cx);
        self.close_hidden_formula_bar(window, cx);
        cx.notify();
        let state = cx.global::<AgentConfig>().state.clone();
        if state.held != self.shown_held {
            if state.held.is_some() && self.shown_held.is_none() {
                self.held_return_focus = self.take_focus_for_bar(&self.held_focus, window, cx);
            }
            if state.held.is_none() && self.shown_held.is_some() {
                let previous = self.held_return_focus.take();
                self.release_focus_from_bar(&self.held_focus.clone(), previous, window, cx);
            }
            self.shown_held = state.held.clone();
        }
        if state.problem == self.shown_settings_problem {
            return;
        }
        if let Some(problem) = &state.problem {
            self.notify(
                Severity::Warning,
                t!("notice.settings_problem", problem = problem),
                cx,
            );
        }
        self.shown_settings_problem = state.problem;
    }

    pub(super) fn decide_held_settings(&mut self, decision: HeldDecision, cx: &mut Context<Self>) {
        // Apply only what the bar showed: a newer file change may have replaced it since.
        agent_settings::decide_held(cx, self.shown_held.clone(), decision);
    }

    pub(super) fn render_held_settings(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let held = self.shown_held.as_ref()?;
        let calm = Calm::of(cx);
        let apply = bar_button(
            "held-apply",
            t!("held.apply"),
            ButtonLook::Standard,
            window,
            cx,
            || Box::new(ApplyHeldSettings),
        );
        let keep = bar_button(
            "held-keep",
            t!("held.keep"),
            ButtonLook::Primary,
            window,
            cx,
            || Box::new(KeepCurrentSettings),
        );
        let ring = self.held_focus.is_focused(window);
        Some(
            calm.band(h_flex(), Rule::Bottom)
                .key_context("HeldSettings")
                .track_focus(&self.held_focus)
                .px_2()
                .py_1()
                .gap_3()
                .items_center()
                .when(ring, |strip| strip.shadow(calm.inset_focus()))
                .child(div().text_color(calm.ink).child("⚠"))
                .child(info::held_text(held, cx))
                .child(apply)
                .child(keep),
        )
    }
}
