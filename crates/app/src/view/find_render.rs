use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::InputState;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button, disabled_dialog_button};
use super::dialog_controls::{
    FieldState, announce_disabled, check_box, list_option, option_row, text_field, toggled,
};
use super::find_bar::{ListMove, find_combo_focus};
use crate::actions::{
    CancelFind, CloseFind, FindNext, ReplaceAllMatches, ReplaceMatch, ToggleFindOptions,
};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::find::{Case, Extent, FindBar, FindCombo, Job, Mode, OptionsRow, Tone};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

const LABEL_WIDTH: f32 = 96.0;
const FIELD_HEIGHT: f32 = 28.0;
const COMBO_WIDTH: f32 = 128.0;
const LIST_ROW_HEIGHT: f32 = 26.0;
const CHECK_WIDTH: f32 = 14.0;

#[derive(Clone, Copy)]
enum Check {
    MatchCase,
    MatchEntire,
}

impl Check {
    fn id(self) -> &'static str {
        match self {
            Check::MatchCase => "find-match-case",
            Check::MatchEntire => "find-match-entire",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Check::MatchCase => t!("find.match_case"),
            Check::MatchEntire => t!("find.match_entire"),
        }
    }

    fn checked(self, bar: &FindBar) -> bool {
        match self {
            Check::MatchCase => bar.options.case == Case::Match,
            Check::MatchEntire => bar.options.extent == Extent::Whole,
        }
    }

    fn focus(self, bar: &FindBar) -> &FocusHandle {
        match self {
            Check::MatchCase => &bar.focus.match_case,
            Check::MatchEntire => &bar.focus.match_entire,
        }
    }

    fn toggle(self, workspace: &mut Workspace, cx: &mut Context<Workspace>) {
        match self {
            Check::MatchCase => workspace.toggle_find_case(cx),
            Check::MatchEntire => workspace.toggle_find_extent(cx),
        }
    }
}

// What the bar needs to know about the workbook and the query to draw itself.
#[derive(Clone, Copy)]
struct Facts {
    has_query: bool,
    read_only: bool,
    busy: bool,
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

fn combo_caption(combo: FindCombo) -> &'static str {
    match combo {
        FindCombo::Within => t!("find.within"),
        FindCombo::Search => t!("find.search"),
        FindCombo::LookIn => t!("find.look_in"),
    }
}

// The visible caption ends with a colon; the accessible name does not, and the search order
// has a name of its own because Spanish labels both the field and the order "Buscar:".
fn combo_name(combo: FindCombo) -> &'static str {
    match combo {
        FindCombo::Within => t!("find.within").trim_end_matches(':'),
        FindCombo::Search => t!("find.search_name"),
        FindCombo::LookIn => t!("find.look_in").trim_end_matches(':'),
    }
}

fn combo_id(combo: FindCombo) -> (&'static str, &'static str) {
    match combo {
        FindCombo::Within => ("find-within", "find-within-list"),
        FindCombo::Search => ("find-search", "find-search-list"),
        FindCombo::LookIn => ("find-look-in", "find-look-in-list"),
    }
}

fn message_row(bar: &FindBar, facts: Facts, cx: &App) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let row = h_flex()
        .id("find-message")
        .flex_1()
        .min_w_0()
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
            bar.results
                .as_ref()
                .map(|results| (Tone::Info, results.status()))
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
            );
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

    fn find_options_row(
        &self,
        bar: &FindBar,
        facts: Facts,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let replace_mode = bar.mode == Mode::Replace;
        let note = replace_mode.then(|| {
            div()
                .text_xs()
                .text_color(calm.ink)
                .child(t!("find.look_in.replace_note"))
        });
        h_flex()
            .id("find-options-row")
            .role(Role::Group)
            .aria_label(t!("find.options_name"))
            .flex_wrap()
            .gap_x_4()
            .gap_y_2()
            .items_center()
            .child(self.find_combo(bar, FindCombo::Within, !facts.busy, window, cx))
            .child(self.find_combo(bar, FindCombo::Search, !facts.busy, window, cx))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(self.find_combo(
                        bar,
                        FindCombo::LookIn,
                        !facts.busy && !replace_mode,
                        window,
                        cx,
                    ))
                    .children(note),
            )
            .child(self.find_check(bar, Check::MatchCase, !facts.busy, window, cx))
            .child(self.find_check(bar, Check::MatchEntire, !facts.busy, window, cx))
    }

    fn find_check(
        &self,
        bar: &FindBar,
        check: Check,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let calm = Calm::of(cx);
        let (id, label, checked, focus) = (
            check.id(),
            check.label(),
            check.checked(bar),
            check.focus(bar),
        );
        let ring = enabled && keyboard_focus(focus, window, cx);
        let row = div()
            .id(id)
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(toggled(checked))
            .min_h(rem_px(FIELD_HEIGHT))
            .flex()
            .items_center()
            .gap_2();
        if !enabled {
            let tone = calm.unavailable_tone();
            return announce_disabled(calm.unavailable(row))
                .child(check_box(checked, false, &tone))
                .child(div().text_sm().child(label));
        }
        option_row(row.track_focus(focus).cursor_pointer(), ring, &calm)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| check.toggle(this, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key.as_str() == "space" {
                    check.toggle(this, cx);
                    cx.stop_propagation();
                }
            }))
            .child(check_box(checked, ring, &calm))
            .child(div().text_sm().text_color(calm.ink).child(label))
    }

    fn find_combo(
        &self,
        bar: &FindBar,
        combo: FindCombo,
        enabled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let (id, list_id) = combo_id(combo);
        let labels = combo.labels();
        let selected = combo.selected(&bar.options, bar.mode);
        let current = labels[selected];
        let open = bar.open_list.filter(|open| open.combo == combo && enabled);
        let focus = find_combo_focus(bar, combo);
        let shape = h_flex()
            .id(id)
            .role(Role::ComboBox)
            .aria_label(combo_name(combo))
            .aria_value(current)
            .aria_expanded(open.is_some())
            .w(rem_px(COMBO_WIDTH))
            .h(rem_px(FIELD_HEIGHT))
            .px(rem_px(8.0))
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().text_sm().child(current))
            .child(Icon::new(IconName::ChevronDown).size_3p5());
        let field = if enabled {
            let mode = if keyboard_focus(focus, window, cx) {
                FieldMode::KeyboardFocused
            } else {
                FieldMode::Rest
            };
            field_surface(shape, &calm, mode)
                .track_focus(focus)
                .cursor_pointer()
                .text_color(calm.ink)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        this.toggle_find_list(combo, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let open = this
                        .find_bar()
                        .and_then(|bar| bar.open_list)
                        .filter(|open| open.combo == combo);
                    match (open, event.keystroke.key.as_str()) {
                        (None, "enter" | "space" | "down") => {
                            this.toggle_find_list(combo, window, cx)
                        }
                        (Some(_), "up") => this.move_find_list(ListMove::Up, cx),
                        (Some(_), "down") => this.move_find_list(ListMove::Down, cx),
                        (Some(_), "home") => this.move_find_list(ListMove::First, cx),
                        (Some(_), "end") => this.move_find_list(ListMove::Last, cx),
                        (Some(open), "enter" | "space") => {
                            this.pick_find_item(combo, open.highlighted, window, cx)
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
        } else {
            announce_disabled(field_surface(shape, &calm, FieldMode::Disabled))
        };
        let list = open.map(|open| {
            deferred(
                v_flex()
                    .id(list_id)
                    .role(Role::ListBox)
                    .aria_label(combo_name(combo))
                    .absolute()
                    .top(rem_px(FIELD_HEIGHT + 2.0))
                    .left_0()
                    .w(rem_px(COMBO_WIDTH))
                    .occlude()
                    .p_1()
                    .bg(calm.dialog_bg)
                    .text_color(calm.ink)
                    .border_1()
                    .border_color(calm.hairline_strong)
                    .rounded_md()
                    .shadow_md()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(labels.into_iter().enumerate().map(|(index, label)| {
                        list_option(
                            h_flex()
                                .id((list_id, index))
                                .role(Role::ListBoxOption)
                                .aria_label(label)
                                .aria_selected(index == selected)
                                .h(rem_px(LIST_ROW_HEIGHT))
                                .px(rem_px(8.0))
                                .gap_2()
                                .items_center()
                                .text_sm()
                                .cursor_pointer(),
                            open.highlighted == index,
                            &calm,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                this.pick_find_item(combo, index, window, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(div().w(rem_px(CHECK_WIDTH)).flex_none().children(
                            (index == selected).then(|| Icon::new(IconName::Check).size_3p5()),
                        ))
                        .child(label)
                    })),
            )
            .priority(1)
        });
        h_flex()
            .gap_2()
            .items_center()
            .child(div().text_sm().child(combo_caption(combo)))
            .child(div().relative().child(field).children(list))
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
            "find-next",
            t!("find.find_next"),
            &bar.focus.find_next,
            ButtonLook::Primary,
            usable,
            || Box::new(FindNext),
        ))
        .child(last)
}
