use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Preset;
use zenkai_i18n::t;

use super::Workspace;
use super::condfmt::{CondFmt, Dialog};
use crate::condfmt::{REPEATS, preset_index, preset_name, repeats_index, repeats_name};
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

const FIELD_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 110.0;
const ROW_HEIGHT: f32 = 26.0;
const CHECK_WIDTH: f32 = 14.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Combo {
    Presets,
    Repeats,
}

#[derive(Clone, Copy)]
pub(super) struct OpenList {
    combo: Combo,
    highlighted: usize,
}

#[derive(Clone, Copy)]
pub(super) enum ListMove {
    Up,
    Down,
    First,
    Last,
}

impl Combo {
    fn labels(self) -> Vec<&'static str> {
        match self {
            Combo::Presets => Preset::ALL.into_iter().map(preset_name).collect(),
            Combo::Repeats => REPEATS.into_iter().map(repeats_name).collect(),
        }
    }

    fn selected(self, dialog: &Dialog) -> usize {
        match self {
            Combo::Presets => preset_index(dialog.preset),
            Combo::Repeats => repeats_index(dialog.repeats),
        }
    }

    fn current_label(self, dialog: &Dialog) -> &'static str {
        match self {
            Combo::Presets => preset_name(dialog.preset),
            Combo::Repeats => repeats_name(dialog.repeats),
        }
    }

    fn focus(self, dialog: &Dialog) -> &FocusHandle {
        match self {
            Combo::Presets => &dialog.list_focus,
            Combo::Repeats => &dialog.choice_focus,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Combo::Presets => "condfmt-presets",
            Combo::Repeats => "condfmt-repeats",
        }
    }

    fn list_id(self) -> &'static str {
        match self {
            Combo::Presets => "condfmt-presets-list",
            Combo::Repeats => "condfmt-repeats-list",
        }
    }

    fn caption(self) -> &'static str {
        match self {
            Combo::Presets => t!("condfmt.preset_label"),
            Combo::Repeats => t!("condfmt.duplicates_label"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Combo::Presets => t!("condfmt.preset_label"),
            Combo::Repeats => t!("condfmt.duplicates_list"),
        }
    }
}

impl Workspace {
    pub(super) fn open_condfmt_list(&mut self, window: &Window, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let combo = if dialog.choice_focus.is_focused(window) {
            Combo::Repeats
        } else if dialog.list_focus.is_focused(window) {
            Combo::Presets
        } else {
            return;
        };
        let highlighted = combo.selected(dialog);
        dialog.open_list = Some(OpenList { combo, highlighted });
        cx.notify();
    }

    fn toggle_condfmt_list(&mut self, combo: Combo, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        window.focus(combo.focus(dialog), cx);
        let closing = dialog.open_list.is_some_and(|open| open.combo == combo);
        let highlighted = combo.selected(dialog);
        dialog.open_list = (!closing).then_some(OpenList { combo, highlighted });
        cx.notify();
    }

    pub(super) fn close_condfmt_list(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        if dialog.open_list.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn move_condfmt_list(&mut self, movement: ListMove, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let Some(open) = dialog.open_list.as_mut() else {
            return;
        };
        let last = open.combo.labels().len().saturating_sub(1);
        open.highlighted = match movement {
            ListMove::Up => open.highlighted.saturating_sub(1),
            ListMove::Down => (open.highlighted + 1).min(last),
            ListMove::First => 0,
            ListMove::Last => last,
        };
        cx.notify();
    }

    pub(super) fn pick_condfmt_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let Some(open) = dialog.open_list else {
            return;
        };
        self.pick_condfmt_item(open.combo, open.highlighted, window, cx);
    }

    fn pick_condfmt_item(
        &mut self,
        combo: Combo,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        match combo {
            Combo::Presets => {
                if let Some(preset) = Preset::ALL.get(index) {
                    dialog.preset = *preset;
                }
            }
            Combo::Repeats => {
                if let Some(repeats) = REPEATS.get(index) {
                    dialog.repeats = *repeats;
                }
            }
        }
        dialog.open_list = None;
        window.focus(combo.focus(dialog), cx);
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn condfmt_combo(
        &self,
        combo: Combo,
        dialog: &Dialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let open = dialog.open_list.filter(|open| open.combo == combo);
        let selected = combo.selected(dialog);
        let labels = combo.labels();
        let current = combo.current_label(dialog);
        let focus = combo.focus(dialog);
        let field = h_flex()
            .id(combo.id())
            .key_context(if open.is_some() {
                "CondFmtComboOpen"
            } else {
                "CondFmtCombo"
            })
            .track_focus(focus)
            .role(Role::ComboBox)
            .aria_label(combo.name())
            .aria_value(current)
            .aria_expanded(open.is_some())
            .w_full()
            .h(rem_px(FIELD_HEIGHT))
            .px(rem_px(8.0))
            .gap_2()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(theme.muted_foreground)
            .bg(theme.popover)
            .cursor_pointer()
            .when(keyboard_focus(focus, window, cx), |field| {
                field.shadow(focus_ring(theme))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.toggle_condfmt_list(combo, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(current),
            )
            .child(
                Icon::new(IconName::ChevronDown)
                    .size_3p5()
                    .text_color(theme.muted_foreground),
            );
        let list = open.map(|open| {
            deferred(
                v_flex()
                    .id(combo.list_id())
                    .role(Role::ListBox)
                    .aria_label(combo.name())
                    .absolute()
                    .top(rem_px(FIELD_HEIGHT + 2.0))
                    .left_0()
                    .right_0()
                    .occlude()
                    .p_1()
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .border_1()
                    .border_color(theme.border)
                    .rounded_md()
                    .shadow_md()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(labels.iter().enumerate().map(|(index, label)| {
                        let highlighted = open.highlighted == index;
                        h_flex()
                            .id((combo.list_id(), index))
                            .role(Role::ListBoxOption)
                            .aria_label(*label)
                            .aria_selected(index == selected)
                            .h(rem_px(ROW_HEIGHT))
                            .px(rem_px(8.0))
                            .gap_2()
                            .items_center()
                            .rounded_sm()
                            .text_sm()
                            .cursor_pointer()
                            .when(highlighted, |row| {
                                row.bg(theme.accent).text_color(theme.accent_foreground)
                            })
                            .hover(|row| row.bg(theme.list_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                                    this.pick_condfmt_item(combo, index, window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .child(div().w(rem_px(CHECK_WIDTH)).flex_none().children(
                                (index == selected).then(|| Icon::new(IconName::Check).size_3p5()),
                            ))
                            .child(*label)
                    })),
            )
            .priority(1)
        });
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(rem_px(LABEL_WIDTH))
                    .flex_none()
                    .text_sm()
                    .child(combo.caption()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(field)
                    .children(list),
            )
    }
}
