use gpui_kit::base::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::dialog_button::{ButtonLook, ignoring_early_keys};
use super::{Severity, Workspace};
use crate::agent_settings::{self, AgentConfig, HeldDecision};
use crate::calm::{Calm, Rule};
use crate::settings_window::info;

impl Workspace {
    pub(super) fn on_settings_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_bridge(cx);
        self.close_hidden_formula_bar(window, cx);
        self.sync_note_editor_settings(window, cx);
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
            self.held_shown_at = cx.background_executor().now();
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

    // Any document that comes on screen while the strip is up (open, restore, switch, close)
    // must not take the keyboard from it, and the strip hands back the newest target.
    pub(super) fn focus_unless_held_strip_has_it(
        &mut self,
        target: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_held.is_some() {
            self.held_return_focus = Some(target.clone());
            if self.held_focus.contains_focused(window, cx) {
                return;
            }
        }
        window.focus(&target, cx);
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
        let (apply, keep) = info::held_buttons(
            t!("held.keep"),
            (ButtonLook::Compact, ButtonLook::CompactPrimaryOnWash),
            window,
            cx,
        );
        let apply = ignoring_early_keys(apply, self.held_shown_at);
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
