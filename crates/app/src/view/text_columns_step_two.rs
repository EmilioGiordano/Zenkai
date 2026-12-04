use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_controls::{FieldState, SECTION_GAP, group_box, section_divider, text_field};
use super::text_columns::{Phase, Wizard};
use super::text_columns_combo::Combo;
use super::text_columns_model::Kind;
use super::text_columns_widgets::{FIELD_HEIGHT, check_row, lead, legend};
use crate::actions::{
    TextToColumnsComma, TextToColumnsConsecutive, TextToColumnsOther, TextToColumnsSemicolon,
    TextToColumnsSpace, TextToColumnsTab,
};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

const RULER_CELL: f32 = 14.0;
const RULER_HEIGHT: f32 = 52.0;

impl Workspace {
    pub(super) fn render_text_step_two(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        match wizard.kind {
            Kind::Delimited => self.render_text_step_two_delimited(wizard, window, cx),
            Kind::FixedWidth => self.render_text_step_two_fixed(wizard, window, cx),
        }
    }

    fn render_text_step_two_delimited(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let calm = Calm::of(cx);
        let group = [
            &wizard.tab_focus,
            &wizard.semicolon_focus,
            &wizard.comma_focus,
            &wizard.space_focus,
        ];
        let current = group
            .iter()
            .position(|handle| handle.is_focused(window))
            .unwrap_or(wizard.delimiter_cursor.min(group.len() - 1));
        let stops: Vec<FocusHandle> = group
            .iter()
            .enumerate()
            .map(|(at, handle)| (*handle).clone().tab_stop(at == current))
            .collect();
        let other_on = wizard.separators.other_on;
        v_flex()
            .gap(rem_px(SECTION_GAP))
            .child(lead(t!("ttc.step2.set_delims"), &calm))
            .child(
                group_box(&calm)
                    .id("ttc-delimiters")
                    .key_context("TextColumnsDelimiters")
                    .role(Role::Group)
                    .aria_label(t!("ttc.delimiters"))
                    .child(legend(t!("ttc.delimiters"), &calm))
                    .child(
                        h_flex()
                            .gap(rem_px(28.0))
                            .child(
                                v_flex()
                                    .child(check_row(
                                        "ttc-tab",
                                        &stops[0],
                                        wizard.separators.tab,
                                        t!("ttc.delim.tab"),
                                        window,
                                        cx,
                                        || Box::new(TextToColumnsTab),
                                    ))
                                    .child(check_row(
                                        "ttc-semicolon",
                                        &stops[1],
                                        wizard.separators.semicolon,
                                        t!("ttc.delim.semicolon"),
                                        window,
                                        cx,
                                        || Box::new(TextToColumnsSemicolon),
                                    ))
                                    .child(check_row(
                                        "ttc-comma",
                                        &stops[2],
                                        wizard.separators.comma,
                                        t!("ttc.delim.comma"),
                                        window,
                                        cx,
                                        || Box::new(TextToColumnsComma),
                                    )),
                            )
                            .child(
                                v_flex()
                                    .child(check_row(
                                        "ttc-space",
                                        &stops[3],
                                        wizard.separators.space,
                                        t!("ttc.delim.space"),
                                        window,
                                        cx,
                                        || Box::new(TextToColumnsSpace),
                                    ))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(check_row(
                                                "ttc-other-check",
                                                &wizard.other_check_focus,
                                                other_on,
                                                t!("ttc.delim.other_char"),
                                                window,
                                                cx,
                                                || Box::new(TextToColumnsOther),
                                            ))
                                            .child(
                                                text_field(
                                                    t!("ttc.delim.other_char"),
                                                    t!("ttc.delim.other_char")
                                                        .trim_end_matches(':'),
                                                    &wizard.other,
                                                    (
                                                        FIELD_HEIGHT,
                                                        if wizard.phase == Phase::Editing {
                                                            FieldState::Editable
                                                        } else {
                                                            FieldState::Disabled
                                                        },
                                                    ),
                                                    window,
                                                    cx,
                                                )
                                                .w(rem_px(64.0)),
                                            ),
                                    ),
                            ),
                    ),
            )
            .children(section_divider(&calm))
            .child(check_row(
                "ttc-consecutive",
                &wizard.consecutive_focus,
                wizard.consecutive,
                t!("ttc.consecutive"),
                window,
                cx,
                || Box::new(TextToColumnsConsecutive),
            ))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().child(t!("ttc.qualifier")))
                    .child(self.text_combo(Combo::Qualifier, wizard, window, cx)),
            )
            .child(self.render_text_preview(wizard, window, cx))
            .into_any_element()
    }

    fn render_text_step_two_fixed(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        v_flex()
            .gap(rem_px(SECTION_GAP))
            .child(lead(t!("ttc.step2.set_widths"), &Calm::of(cx)))
            .child(self.render_text_ruler(wizard, window, cx))
            .child(self.render_text_preview(wizard, window, cx))
            .into_any_element()
    }

    fn render_text_ruler(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(cx);
        let characters: Vec<char> = wizard.preview.longest_line.chars().collect();
        let cells = characters.len() + 1;
        let caret_shown = wizard.ruler_focus.is_focused(window);
        let ring = keyboard_focus(&wizard.ruler_focus, window, cx);
        let mut ruler = h_flex()
            .id("ttc-ruler-cells")
            .overflow_x_scroll()
            .track_scroll(&wizard.ruler_scroll)
            .px(rem_px(2.0))
            .font_family("monospace")
            .text_xs()
            .border_b_1()
            .border_color(theme.border);
        for index in 0..cells {
            let is_break = wizard.breaks.contains(&(index as u32));
            let selected = wizard.selected_break == Some(index as u32);
            let character = characters
                .get(index)
                .map(|found| found.to_string())
                .unwrap_or_default();
            ruler = ruler.child(
                div()
                    .id(("ttc-break", index))
                    .relative()
                    .w(rem_px(RULER_CELL))
                    .h(rem_px(RULER_HEIGHT))
                    .flex_none()
                    .child(
                        div()
                            .absolute()
                            .top(rem_px(16.0))
                            .left_0()
                            .w_full()
                            .flex()
                            .justify_center()
                            .line_height(rem_px(20.0))
                            .child(character),
                    )
                    .when(is_break, |cell| {
                        cell.child(
                            div()
                                .absolute()
                                .top(rem_px(12.0))
                                .left(rem_px(-1.0))
                                .h(rem_px(24.0))
                                .w(rem_px(if selected { 3.0 } else { 2.0 }))
                                .bg(if selected {
                                    theme.primary
                                } else {
                                    calm.muted_text
                                }),
                        )
                    })
                    .when(selected, |cell| {
                        cell.child(
                            div()
                                .absolute()
                                .top_0()
                                .left(rem_px(-4.0))
                                .line_height(rem_px(12.0))
                                .text_color(theme.primary)
                                .child("\u{25be}"),
                        )
                    })
                    .when(caret_shown && wizard.caret == index, |cell| {
                        cell.child(
                            div()
                                .absolute()
                                .top(rem_px(38.0))
                                .left_0()
                                .w_full()
                                .flex()
                                .justify_center()
                                .line_height(rem_px(12.0))
                                .text_size(rem_px(9.0))
                                .child("\u{25b2}"),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.text_ruler_press(index, event.click_count, window, cx)
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                        this.text_ruler_drag(index, cx)
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, _| this.text_ruler_release()),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, _| this.text_ruler_release()),
                    ),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(calm.muted_text)
                    .child(t!("ttc.step2.ruler_help")),
            )
            .child(
                v_flex()
                    .id("ttc-ruler")
                    .key_context("TextColumnsRuler")
                    .track_focus(&wizard.ruler_focus)
                    .role(Role::Group)
                    .aria_label(t!("ttc.step2.ruler_help"))
                    .rounded_sm()
                    .bg(calm.dialog_bg)
                    .when(ring, |frame| frame.shadow(calm.gap_focus(calm.dialog_bg)))
                    .child(ruler),
            )
            .into_any_element()
    }
}
