use std::f32::consts::PI;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{HAlign, VAlign};

use super::Workspace;
use super::format_dialog_view::secondary_text;
use super::format_font_tab::{CheckRow, ClickCheck};
use crate::contrast::readable;
use crate::focus_ring::focus_ring;
use crate::font_draft::Check;
use crate::format_alignment::{AlignList, parse_degrees};
use crate::format_dialog::FormatDialog;
use crate::format_font::Move;
use crate::interface_scale::rem_px;

const FIELD_HEIGHT: f32 = 32.0;
const DIAL_WIDTH: f32 = 120.0;
const DIAL_HEIGHT: f32 = 100.0;
const PIVOT_X: f32 = 30.0;
const PIVOT_Y: f32 = 50.0;
const NEEDLE_RADIUS: f32 = 34.0;
const SAMPLE_RADIUS: f32 = 50.0;
const DANGER_CONTRAST: f32 = 3.0;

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

fn group_title(text: &'static str, color: Hsla) -> Div {
    div().flex_none().text_sm().text_color(color).child(text)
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
        let theme = cx.theme();
        let secondary = secondary_text(theme);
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
                v_flex()
                    .gap_1()
                    .child(group_title(t!("format.align.text_alignment"), secondary))
                    .child(
                        h_flex()
                            .gap_3()
                            .child(self.align_dropdown(dialog, AlignList::Horizontal, window, cx))
                            .child(self.align_dropdown(dialog, AlignList::Vertical, window, cx)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(group_title(t!("format.align.text_control"), secondary))
                    .child(
                        h_flex()
                            .gap_3()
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
            .child(
                v_flex()
                    .gap_1()
                    .child(group_title(t!("format.align.orientation"), secondary))
                    .child(
                        h_flex()
                            .gap_3()
                            .items_start()
                            .child(self.dial(dialog, window, cx))
                            .child(self.degrees_column(dialog, window, cx)),
                    ),
            )
            .child(div().text_sm().text_color(secondary).child(if mixed {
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
        match list {
            AlignList::Horizontal => {
                let options = [
                    HAlign::General,
                    HAlign::Left,
                    HAlign::Center,
                    HAlign::Right,
                    HAlign::CenterContinuous,
                ];
                let rows = options
                    .into_iter()
                    .enumerate()
                    .map(|(index, align)| {
                        let theme = cx.theme();
                        self.list_row(
                            ("format-halign-row", index),
                            h_align_label(align).to_string(),
                            dialog.align.draft.horizontal() == Some(align),
                            false,
                            theme,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.choose_horizontal(align, window, cx),
                        ))
                    })
                    .collect::<Vec<_>>();
                let value = dialog
                    .align
                    .draft
                    .horizontal()
                    .map(h_align_label)
                    .unwrap_or_default()
                    .to_string();
                self.dropdown_button(
                    Dropdown {
                        id: "format-halign",
                        label: t!("format.align.horizontal"),
                        value,
                        list: AlignList::Horizontal,
                        focus: &dialog.align.horizontal_focus,
                        toggle: Workspace::toggle_horizontal_list,
                        rows,
                    },
                    window,
                    cx,
                )
            }
            AlignList::Vertical => {
                let options = [VAlign::Top, VAlign::Center, VAlign::Bottom];
                let rows = options
                    .into_iter()
                    .enumerate()
                    .map(|(index, align)| {
                        let theme = cx.theme();
                        self.list_row(
                            ("format-valign-row", index),
                            v_align_label(align).to_string(),
                            dialog.align.draft.vertical() == Some(align),
                            false,
                            theme,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.choose_vertical(align, window, cx),
                        ))
                    })
                    .collect::<Vec<_>>();
                let value = dialog
                    .align
                    .draft
                    .vertical()
                    .map(v_align_label)
                    .unwrap_or_default()
                    .to_string();
                self.dropdown_button(
                    Dropdown {
                        id: "format-valign",
                        label: t!("format.align.vertical"),
                        value,
                        list: AlignList::Vertical,
                        focus: &dialog.align.vertical_focus,
                        toggle: Workspace::toggle_vertical_list,
                        rows,
                    },
                    window,
                    cx,
                )
            }
        }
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
        let theme = cx.theme();
        let secondary = secondary_text(theme);
        let focused = focus.is_focused(window);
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
            .child(field_label(label, secondary))
            .child(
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
                    .rounded_md()
                    .border_1()
                    .border_color(theme.muted_foreground)
                    .bg(theme.background)
                    .cursor_pointer()
                    .when(focused, |row| row.shadow(focus_ring(theme)))
                    .on_click(cx.listener(move |this, _, window, cx| toggle(this, window, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_sm()
                            .child(value),
                    )
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size_3p5()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .children(open.then(|| {
                div()
                    .id("format-align-list")
                    .role(Role::ListBox)
                    .aria_label(label)
                    .flex_none()
                    .border_1()
                    .border_color(theme.muted_foreground)
                    .rounded_md()
                    .bg(theme.background)
                    .py_1()
                    .children(rows)
            }))
    }

    fn dial(&self, dialog: &FormatDialog, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let secondary = secondary_text(theme);
        let stacked = dialog.align.draft.stacked();
        let degrees = if stacked {
            None
        } else {
            parse_degrees(&dialog.align.degrees.read(cx).value())
        };
        let label = match degrees {
            Some(angle) => format!("{}: {angle}°", t!("format.align.dial")),
            None => t!("format.align.dial").to_string(),
        };
        let focused = !stacked && dialog.align.dial_focus.is_focused(window);
        let mut face = div()
            .id("format-dial")
            .key_context("FormatDial")
            .role(Role::Slider)
            .aria_label(label)
            .relative()
            .w(rem_px(DIAL_WIDTH))
            .h(rem_px(DIAL_HEIGHT))
            .flex_none()
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .bg(theme.background)
            .when(focused, |dial| dial.shadow(focus_ring(theme)));
        if !stacked {
            face = face.track_focus(&dialog.align.dial_focus);
        }
        face.child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(50.0))
                .text_xs()
                .text_color(secondary)
                .child("+90"),
        )
        .child(
            div()
                .absolute()
                .top(px(42.0))
                .right(px(6.0))
                .text_xs()
                .text_color(secondary)
                .child("0"),
        )
        .child(
            div()
                .absolute()
                .bottom(px(2.0))
                .left(px(50.0))
                .text_xs()
                .text_color(secondary)
                .child("−90"),
        )
        .child(
            div()
                .absolute()
                .left(px(PIVOT_X - 4.0))
                .top(px(PIVOT_Y - 4.0))
                .size(px(8.0))
                .rounded_md()
                .bg(secondary),
        )
        .children(degrees.into_iter().flat_map(|angle| {
            let radians = f32::from(angle) * PI / 180.0;
            let dot = div()
                .absolute()
                .left(px(PIVOT_X + NEEDLE_RADIUS * radians.cos() - 5.0))
                .top(px(PIVOT_Y - NEEDLE_RADIUS * radians.sin() - 5.0))
                .size(px(10.0))
                .rounded_md()
                .bg(theme.primary);
            let sample = div()
                .absolute()
                .left(px(
                    (PIVOT_X + SAMPLE_RADIUS * radians.cos()).clamp(2.0, DIAL_WIDTH - 36.0)
                ))
                .top(px(
                    (PIVOT_Y - SAMPLE_RADIUS * radians.sin()).clamp(2.0, DIAL_HEIGHT - 14.0)
                ))
                .text_sm()
                .child(t!("format.align.dial_sample"));
            [dot, sample]
        }))
        .children(stacked.then(|| {
            div()
                .absolute()
                .left(px(44.0))
                .top(px(40.0))
                .text_sm()
                .text_color(secondary)
                .child(t!("format.align.dial_sample"))
        }))
    }

    fn degrees_column(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let secondary = secondary_text(theme);
        let pane = &dialog.align;
        let field = if pane.draft.stacked() {
            // Plain text while stacked, so Tab skips the field; unchecking restores
            // the previous degrees into the input.
            div()
                .h(rem_px(FIELD_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .px(rem_px(8.0))
                .text_sm()
                .text_color(secondary)
                .child(
                    pane.draft
                        .previous_degrees
                        .map(|angle| angle.to_string())
                        .unwrap_or_default(),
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
            .child(field_label(t!("format.align.degrees"), secondary))
            .child(field)
            .children(pane.degrees_refused.then(|| {
                let danger = readable(
                    theme.danger,
                    theme.background,
                    theme.foreground,
                    DANGER_CONTRAST,
                );
                h_flex()
                    .id("format-align-degrees-refused")
                    .role(Role::Alert)
                    .gap_1()
                    .items_start()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size_3p5()
                            .text_color(danger),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(danger)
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
