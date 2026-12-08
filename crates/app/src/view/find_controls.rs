use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_controls::{announce_disabled, check_box, list_option, option_row, toggled};
use super::find_bar::{ListMove, find_combo_focus};
use super::find_render::{FIELD_HEIGHT, Facts};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::find::{Case, Extent, FindBar, FindCombo, Mode};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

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

impl Workspace {
    pub(super) fn find_options_row(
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
        let row = h_flex()
            .id("find-options-row")
            .role(Role::Group)
            .aria_label(t!("find.options_name"))
            .flex_wrap()
            .gap_x_4()
            .gap_y_2()
            .items_center();
        let row = if calm.high_contrast {
            row.border_1()
                .border_color(calm.ink)
                .rounded(rem_px(6.0))
                .px_3()
                .py(rem_px(10.0))
        } else {
            row.border_t_1().border_color(calm.hairline).pt_2()
        };
        row.child(self.find_combo(bar, FindCombo::Within, !facts.busy, window, cx))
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
            .debug_selector(move || id.to_string())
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
        let viewport = window.viewport_size();
        let layers = open.map(|open| {
            let backdrop = div()
                .occlude()
                .w(viewport.width)
                .h(viewport.height)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_find_list(cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        this.close_find_list(cx);
                        cx.stop_propagation();
                    }),
                );
            let backdrop = deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(px(0.0), px(0.0)))
                    .child(backdrop),
            )
            .priority(1);
            let list = deferred(
                v_flex()
                    .id(list_id)
                    .role(Role::ListBox)
                    .aria_label(combo_name(combo))
                    .absolute()
                    .top(rem_px(FIELD_HEIGHT + 2.0))
                    .left_0()
                    .min_w(rem_px(COMBO_WIDTH))
                    .whitespace_nowrap()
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
            .priority(2);
            [backdrop, list]
        });
        let caption = div()
            .text_sm()
            .whitespace_nowrap()
            .child(combo_caption(combo));
        let caption = if enabled {
            caption
        } else {
            calm.unavailable(caption)
        };
        h_flex().gap_2().items_center().child(caption).child(
            div()
                .relative()
                .child(field)
                .children(layers.into_iter().flatten()),
        )
    }
}
