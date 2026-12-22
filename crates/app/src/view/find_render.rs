use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::InputState;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button, disabled_dialog_button};
use super::dialog_controls::{FieldState, announce_disabled, text_field};
use crate::actions::{
    CancelFind, CloseFind, FindAll, FindNext, ReplaceAllMatches, ReplaceMatch, ToggleFindOptions,
};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::find::{FindBar, Job, Mode, OptionsRow, Tone};
use crate::interface_scale::rem_px;

const LABEL_WIDTH: f32 = 112.0;
// Below about 900 px of bar the message takes its own line above the buttons.
const MESSAGE_MIN_WIDTH: f32 = 440.0;
pub(super) const FIELD_HEIGHT: f32 = 28.0;

// What the bar needs to know about the workbook and the query to draw itself.
#[derive(Clone, Copy)]
pub(super) struct Facts {
    pub(super) has_query: bool,
    pub(super) read_only: bool,
    pub(super) busy: bool,
}

fn row_label(text: &'static str, calm: &Calm) -> Div {
    div()
        .w(rem_px(LABEL_WIDTH))
        .flex_none()
        .text_sm()
        .text_color(calm.ink)
        .child(text)
}

// A field that cannot be typed in now: its text, dimmed, out of the tab order.
fn locked_field(
    id: &'static str,
    name: &'static str,
    text: SharedString,
    calm: &Calm,
) -> Stateful<Div> {
    announce_disabled(
        field_surface(
            div()
                .id(id)
                .role(Role::TextInput)
                .aria_label(name)
                .flex_1()
                .min_w_0()
                .h(rem_px(FIELD_HEIGHT))
                .px(rem_px(8.0))
                .flex()
                .items_center()
                .text_sm()
                .overflow_hidden()
                .whitespace_nowrap(),
            calm,
            FieldMode::Disabled,
        )
        .child(text),
    )
}

fn field_row(
    (label, name): (&'static str, &'static str),
    id: &'static str,
    input: &Entity<InputState>,
    editable: bool,
    window: &Window,
    cx: &App,
) -> Div {
    let calm = Calm::of(cx);
    let field = if editable {
        text_field(
            id,
            name,
            input,
            (FIELD_HEIGHT, FieldState::Editable),
            window,
            cx,
        )
        .flex_1()
        .into_any_element()
    } else {
        locked_field(id, name, input.read(cx).value(), &calm).into_any_element()
    };
    h_flex()
        .items_center()
        .gap_2()
        .child(row_label(label, &calm))
        .child(
            div()
                .flex_1()
                .max_w(rem_px(520.0))
                .min_w_0()
                .flex()
                .child(field),
        )
}

fn message_row(bar: &FindBar, facts: Facts, cx: &App) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let row = h_flex()
        .id("find-message")
        .flex_1()
        .min_w(rem_px(MESSAGE_MIN_WIDTH))
        .gap_2()
        .items_center()
        .text_sm();
    if facts.busy {
        let label = match &bar.job {
            Job::Replacing(..) => t!("busy.replacing"),
            Job::Idle | Job::Searching(_) => t!("busy.searching"),
        };
        let indicator = if cx.reduce_motion() {
            None
        } else {
            Some(Spinner::new().color(calm.muted_text))
        };
        return row
            .role(Role::Status)
            .text_color(calm.ink)
            .children(indicator)
            .child(label);
    }
    let (tone, text) = bar
        .message
        .text(bar.row)
        .or_else(|| {
            bar.results.as_ref().map(|results| match results.list {
                Some(_) => results.count_line(),
                None => (Tone::Info, results.status()),
            })
        })
        .or_else(|| {
            (bar.mode == Mode::Replace && facts.read_only)
                .then(|| (Tone::Warning, t!("notice.read_only_refused").to_string()))
        })
        .unwrap_or_else(|| (Tone::Info, t!("find.status_empty").to_string()));
    match tone {
        Tone::Info => row
            .role(Role::Status)
            .text_color(calm.muted_text)
            .child(text),
        Tone::Warning => row
            .role(Role::Alert)
            .text_color(calm.ink)
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size_3p5()
                    .flex_none()
                    .text_color(calm.danger_text),
            )
            .child(div().min_w_0().child(text)),
    }
}

impl Workspace {
    pub(super) fn render_find(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // No list drawn unless the list sets its height below.
        self.find_list_drawn.set(Pixels::default());
        let document = self.documents.active()?;
        let bar = document.find.as_ref()?;
        let calm = Calm::of(cx);
        let facts = Facts {
            has_query: !bar.input.read(cx).value().is_empty(),
            read_only: document.read_only,
            busy: bar.job.is_busy_shown(),
        };
        let panel = v_flex()
            .id("find-bar")
            .key_context("FindBar")
            .track_focus(&bar.focus.bar)
            // Index 1 keeps the stops of an open popover, a group at index 0, out of the bar.
            .tab_index(1)
            .tab_group()
            .role(Role::Search)
            .aria_label(t!("find.region"))
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .bg(calm.dialog_bg)
            .text_color(calm.ink)
            .border_b_1()
            .border_color(calm.hairline_strong)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    if let Some(bar) = this.find_bar_mut()
                        && bar.open_list.take().is_some()
                    {
                        cx.notify();
                    }
                }),
            );
        let panel = Self::with_find_bar_focus(panel, cx)
            .child(self.find_what_row(bar, facts, window, cx))
            .when(bar.mode == Mode::Replace, |panel| {
                panel.child(field_row(
                    (t!("find.replace_with"), t!("find.replace_name")),
                    "find-replace-with",
                    &bar.replace,
                    !facts.busy && bar.replace_enabled(facts.read_only),
                    window,
                    cx,
                ))
            })
            .when(bar.row == OptionsRow::Expanded, |panel| {
                panel.child(self.find_options_row(bar, facts, window, cx))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(message_row(bar, facts, cx))
                    .child(find_buttons(bar, facts, window, cx)),
            )
            .children(self.render_find_list(bar, window, cx));
        Some(panel.into_any_element())
    }

    fn find_what_row(&self, bar: &FindBar, facts: Facts, window: &Window, cx: &App) -> Div {
        let expanded = bar.row == OptionsRow::Expanded;
        let label = if expanded {
            t!("find.options_less")
        } else {
            t!("find.options_more")
        };
        let toggle = if facts.busy {
            disabled_dialog_button("find-options", label, ButtonLook::Compact, cx)
        } else {
            dialog_button(
                "find-options",
                label,
                &bar.focus.options,
                ButtonLook::Compact,
                (window, cx),
                || Box::new(ToggleFindOptions),
            )
        };
        field_row(
            (t!("find.what"), t!("find.what_name")),
            "find-what",
            &bar.input,
            !facts.busy,
            window,
            cx,
        )
        .child(toggle.aria_expanded(expanded))
    }
}

// Replace All, Replace, Find Next and Close, in the order of Excel's buttons; Find All joins
// them with its results list. While the bar is busy Cancel takes the place of Close.
fn find_buttons(bar: &FindBar, facts: Facts, window: &Window, cx: &App) -> Div {
    let usable = facts.has_query && !facts.busy;
    let replace = bar.mode == Mode::Replace;
    let replace_usable = usable && bar.replace_enabled(facts.read_only);
    let button = |id: &'static str,
                  label: &'static str,
                  focus: &FocusHandle,
                  look: ButtonLook,
                  enabled: bool,
                  action: fn() -> Box<dyn Action>| {
        if enabled {
            dialog_button(id, label, focus, look, (window, cx), action)
                .debug_selector(|| id.to_string())
        } else {
            disabled_dialog_button(id, label, look, cx)
        }
    };
    let last = if facts.busy {
        dialog_button(
            "find-cancel",
            t!("button.cancel"),
            &bar.focus.close,
            ButtonLook::Standard,
            (window, cx),
            || Box::new(CancelFind),
        )
    } else {
        dialog_button(
            "find-close",
            t!("find.close"),
            &bar.focus.close,
            ButtonLook::Standard,
            (window, cx),
            || Box::new(CloseFind),
        )
        .debug_selector(|| "find-close".to_string())
    };
    h_flex()
        .ml_auto()
        .gap_2()
        .items_center()
        .when(replace, |row| {
            row.child(button(
                "find-replace-all",
                t!("find.replace_all"),
                &bar.focus.replace_all,
                ButtonLook::Standard,
                replace_usable,
                || Box::new(ReplaceAllMatches),
            ))
            .child(button(
                "find-replace-one",
                t!("find.replace_one"),
                &bar.focus.replace_one,
                ButtonLook::Standard,
                replace_usable,
                || Box::new(ReplaceMatch),
            ))
        })
        .child(button(
            "find-all",
            t!("find.find_all"),
            &bar.focus.find_all,
            ButtonLook::Standard,
            usable,
            || Box::new(FindAll),
        ))
        .child(button(
            "find-next",
            t!("find.find_next"),
            &bar.focus.find_next,
            ButtonLook::Primary,
            usable,
            || Box::new(FindNext),
        ))
        .child(last)
}
