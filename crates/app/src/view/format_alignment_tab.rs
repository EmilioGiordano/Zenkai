use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{HAlign, VAlign};

use super::Workspace;
use super::dialog_controls::announce_disabled;
use super::format_font_tab::{CheckRow, ClickCheck};
use super::text_columns_widgets::{group_box, legend, section_divider};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::focus_ring::keyboard_focus;
use crate::font_draft::Check;
use crate::format_alignment::{AlignList, H_OPTIONS, V_OPTIONS};
use crate::format_dialog::FormatDialog;
use crate::format_font::Move;
use crate::interface_scale::rem_px;

const FIELD_HEIGHT: f32 = 32.0;

struct Dropdown<'a> {
    id: &'static str,
    label: &'static str,
    value: String,
    list: AlignList,
    focus: &'a FocusHandle,
    toggle: ClickCheck,
    rows: Vec<Stateful<Div>>,
}

fn h_align_label(align: HAlign) -> &'static str {
    match align {
        HAlign::General => t!("format.align.h_general"),
        HAlign::Left => t!("format.align.h_left"),
        HAlign::Center => t!("format.align.h_center"),
        HAlign::Right => t!("format.align.h_right"),
        HAlign::CenterContinuous => t!("format.align.h_across"),
    }
}

fn v_align_label(align: VAlign) -> &'static str {
    match align {
        VAlign::Top => t!("format.align.v_top"),
        VAlign::Center => t!("format.align.v_center"),
        VAlign::Bottom => t!("format.align.v_bottom"),
        // File-only values have no control here and open blank, kept on save.
        VAlign::Justify | VAlign::Distributed => "",
    }
}

fn field_label(text: &'static str, color: Hsla) -> Div {
    div().flex_none().text_sm().text_color(color).child(text)
}

impl Workspace {
    pub(super) fn render_alignment_tab(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let pane = &dialog.align;
        let draft = &pane.draft;
        let mixed = draft.horizontal().is_none()
            || draft.vertical().is_none()
            || matches!(draft.wrap_check(), Check::Mixed)
            || matches!(draft.shrink_check(), Check::Mixed)
            || matches!(draft.vertical_check(), Check::Mixed);
        v_flex()
            .size_full()
            .gap_3()
            .child(
                group_box(&calm)
                    .child(legend(t!("format.align.text_alignment"), &calm))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(self.align_dropdown(dialog, AlignList::Horizontal, window, cx))
                            .child(self.align_dropdown(dialog, AlignList::Vertical, window, cx)),
                    ),
            )
            .children(section_divider(&calm))
            .child(
                group_box(&calm)
                    .child(legend(t!("format.align.text_control"), &calm))
                    .child(
                        h_flex()
                            .gap(rem_px(20.0))
                            .child(self.render_check(
                                CheckRow {
                                    id: "format-align-wrap",
                                    text: t!("format.align.wrap"),
                                    check: draft.wrap_check(),
                                    focus: &pane.wrap_focus,
                                    click: Workspace::click_align_wrap,
                                },
                                window,
                                cx,
                            ))
                            .child(self.render_check(
                                CheckRow {
                                    id: "format-align-shrink",
                                    text: t!("format.align.shrink"),
                                    check: draft.shrink_check(),
                                    focus: &pane.shrink_focus,
                                    click: Workspace::click_align_shrink,
                                },
                                window,
                                cx,
                            )),
                    ),
            )
            .children(section_divider(&calm))
            .child(
                group_box(&calm)
                    .child(legend(t!("format.align.orientation"), &calm))
                    .child(
                        h_flex()
                            .gap_3()
                            .items_start()
                            .child(self.dial(dialog, window, cx))
                            .child(self.degrees_column(dialog, window, cx)),
                    ),
            )
            .child(div().text_xs().text_color(calm.muted_text).child(if mixed {
                t!("format.align.mixed")
            } else {
                t!("format.align.only_changes")
            }))
    }

    fn align_dropdown(
        &self,
        dialog: &FormatDialog,
        list: AlignList,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let pane = &dialog.align;
        match list {
            AlignList::Horizontal => {
                let chosen = pane.draft.horizontal();
                let rows = self.option_rows(
                    "format-halign-row",
                    &H_OPTIONS,
                    h_align_label,
                    chosen,
                    Workspace::choose_horizontal,
                    cx,
                );
                self.dropdown_button(
                    Dropdown {
                        id: "format-halign",
                        label: t!("format.align.horizontal"),
                        value: chosen.map(h_align_label).unwrap_or_default().to_string(),
                        list,
                        focus: &pane.horizontal_focus,
                        toggle: Workspace::toggle_horizontal_list,
                        rows,
                    },
                    window,
                    cx,
                )
            }
            AlignList::Vertical => {
                let chosen = pane.draft.vertical();
                let rows = self.option_rows(
                    "format-valign-row",
                    &V_OPTIONS,
                    v_align_label,
                    chosen,
                    Workspace::choose_vertical,
                    cx,
                );
                self.dropdown_button(
                    Dropdown {
                        id: "format-valign",
                        label: t!("format.align.vertical"),
                        value: chosen.map(v_align_label).unwrap_or_default().to_string(),
                        list,
                        focus: &pane.vertical_focus,
                        toggle: Workspace::toggle_vertical_list,
                        rows,
                    },
                    window,
                    cx,
                )
            }
        }
    }

    fn option_rows<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: &[T],
        label: fn(T) -> &'static str,
        chosen: Option<T>,
        choose: fn(&mut Workspace, T, &mut Window, &mut Context<Workspace>),
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let calm = Calm::of(cx);
        options
            .iter()
            .copied()
            .enumerate()
            .map(|(index, option)| {
                self.list_row(
                    (id, index),
                    label(option).to_string(),
                    chosen == Some(option),
                    false,
                    &calm,
                )
                .on_click(cx.listener(move |this, _, window, cx| choose(this, option, window, cx)))
            })
            .collect()
    }

    fn dropdown_button(
        &self,
        dropdown: Dropdown,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let Dropdown {
            id,
            label,
            value,
            list,
            focus,
            toggle,
            rows,
        } = dropdown;
        let calm = Calm::of(cx);
        let focused = keyboard_focus(focus, window, cx);
        let open = self
            .format_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.align.open == Some(list));
        let name = if value.is_empty() {
            label.to_string()
        } else {
            format!("{label}: {value}")
        };
        v_flex()
            .flex_1()
            .gap_1()
            .child(field_label(label, calm.muted_text))
            .child(
                field_surface(
                    h_flex()
                        .id(id)
                        .key_context("FormatAlignList")
                        .track_focus(focus)
                        .role(Role::Button)
                        .aria_label(name)
                        .aria_expanded(open)
                        .h(rem_px(FIELD_HEIGHT))
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .px(rem_px(8.0))
                        .cursor_pointer(),
                    &calm,
                    if focused {
                        FieldMode::KeyboardFocused
                    } else {
                        FieldMode::Rest
                    },
                )
                .on_click(cx.listener(move |this, _, window, cx| toggle(this, window, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_sm()
                        .text_color(calm.ink)
                        .child(value),
                )
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size_3p5()
                        .text_color(calm.muted_text),
                ),
            )
            .children(open.then(|| {
                div()
                    .id("format-align-list")
                    .role(Role::ListBox)
                    .aria_label(label)
                    .flex_none()
                    .border_1()
                    .border_color(calm.hairline_strong)
                    .rounded_md()
                    .bg(calm.dialog_bg)
                    .shadow_md()
                    .py_1()
                    .children(rows)
            }))
    }

    fn degrees_column(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let pane = &dialog.align;
        let field = if pane.draft.stacked() {
            // Plain text while stacked, so Tab skips the field; unchecking restores
            // the previous degrees into the input.
            announce_disabled(
                calm.disabled(
                    div()
                        .id("format-align-degrees-disabled")
                        .h(rem_px(FIELD_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px(rem_px(8.0))
                        .rounded_md()
                        .border_1()
                        .border_color(calm.control_border)
                        .bg(calm.field_bg)
                        .text_sm()
                        .text_color(calm.muted_text)
                        .child(
                            pane.draft
                                .previous_degrees
                                .map(|angle| angle.to_string())
                                .unwrap_or_default(),
                        ),
                ),
            )
            .into_any_element()
        } else {
            self.input_field(
                &pane.degrees,
                t!("format.align.degrees"),
                pane.degrees_refused,
                window,
                cx,
            )
            .into_any_element()
        };
        v_flex()
            .flex_1()
            .gap_1()
            .child(field_label(t!("format.align.degrees"), calm.muted_text))
            .child(field)
            .children(pane.degrees_refused.then(|| {
                h_flex()
                    .id("format-align-degrees-refused")
                    .role(Role::Alert)
                    .gap_1()
                    .items_start()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size_3p5()
                            .text_color(calm.danger_text),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(calm.danger_text)
                            .child(t!("notice.invalid_degrees")),
                    )
            }))
            .child(self.render_check(
                CheckRow {
                    id: "format-vertical-text",
                    text: t!("format.align.vertical_text"),
                    check: pane.draft.vertical_check(),
                    focus: &pane.vertical_text_focus,
                    click: Workspace::click_vertical_text,
                },
                window,
                cx,
            ))
    }

    pub(super) fn step_align_list(&mut self, list: AlignList, key: Move, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        match list {
            AlignList::Horizontal => dialog.align.draft.step_horizontal(key),
            AlignList::Vertical => dialog.align.draft.step_vertical(key),
        }
        cx.notify();
    }

    fn toggle_horizontal_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_align_list(AlignList::Horizontal, window, cx);
    }

    fn toggle_vertical_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_align_list(AlignList::Vertical, window, cx);
    }

    fn toggle_align_list(&mut self, list: AlignList, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.open = match dialog.align.open {
                Some(open) if open == list => None,
                _ => Some(list),
            };
            let focus = match list {
                AlignList::Horizontal => dialog.align.horizontal_focus.clone(),
                AlignList::Vertical => dialog.align.vertical_focus.clone(),
            };
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    fn choose_horizontal(&mut self, align: HAlign, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_dialog_h_align(align, cx);
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.open = None;
            let focus = dialog.align.horizontal_focus.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn choose_vertical(&mut self, align: VAlign, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_dialog_v_align(align, cx);
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.open = None;
            let focus = dialog.align.vertical_focus.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }
}
