use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Qualifier;
use zenkai_i18n::t;

use super::Workspace;
use super::remove_duplicates_warning::radio_circle;
use super::text_columns::{Phase, Wizard};
use super::text_columns_model::Kind;
use super::text_columns_widgets::{check_row, field_row, muted};
use crate::actions::{
    TextToColumnsComma, TextToColumnsConsecutive, TextToColumnsOther, TextToColumnsQualifierDouble,
    TextToColumnsQualifierNone, TextToColumnsQualifierSingle, TextToColumnsSemicolon,
    TextToColumnsSpace, TextToColumnsTab,
};
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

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
        let theme = cx.theme();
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
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step2.set_delims")))
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.delimiters")),
            )
            .child(
                div()
                    .id("ttc-delimiters")
                    .key_context("TextColumnsDelimiters")
                    .role(Role::Group)
                    .aria_label(t!("ttc.delimiters"))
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
                    ))
                    .child(check_row(
                        "ttc-space",
                        &stops[3],
                        wizard.separators.space,
                        t!("ttc.delim.space"),
                        window,
                        cx,
                        || Box::new(TextToColumnsSpace),
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(check_row(
                        "ttc-other-check",
                        &wizard.other_check_focus,
                        wizard.separators.other_on,
                        t!("ttc.delim.other_char"),
                        window,
                        cx,
                        || Box::new(TextToColumnsOther),
                    ))
                    .child(field_row(
                        t!("ttc.delim.other_char"),
                        &wizard.other,
                        wizard.phase != Phase::Editing,
                        window,
                        cx,
                    )),
            )
            .child(check_row(
                "ttc-consecutive",
                &wizard.consecutive_focus,
                wizard.consecutive,
                t!("ttc.consecutive"),
                window,
                cx,
                || Box::new(TextToColumnsConsecutive),
            ))
            .child(self.render_text_qualifier(wizard, window, cx))
            .child(self.render_text_preview(wizard, window, cx))
            .into_any_element()
    }

    fn render_text_qualifier(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let options = [
            (Qualifier::DoubleQuote, t!("ttc.qualifier.double")),
            (Qualifier::SingleQuote, t!("ttc.qualifier.single")),
            (Qualifier::None, t!("ttc.qualifier.none")),
        ];
        let order = [
            Qualifier::DoubleQuote,
            Qualifier::SingleQuote,
            Qualifier::None,
        ];
        let current = order
            .iter()
            .position(|option| *option == wizard.qualifier)
            .unwrap_or(0);
        let mut list = v_flex()
            .id("ttc-qualifier")
            .key_context("TextColumnsQualifier")
            .track_focus(&wizard.qualifier_focus)
            .role(Role::ListBox)
            .aria_label(t!("ttc.qualifier"))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let at = match event.keystroke.key.as_str() {
                    "up" | "left" => current.checked_sub(1),
                    "down" | "right" => (current + 1 < order.len()).then_some(current + 1),
                    _ => return,
                };
                if let Some(next) = at {
                    this.text_set_qualifier(order[next], cx);
                }
                cx.stop_propagation();
            }));
        for (qualifier, label) in options {
            let selected = wizard.qualifier == qualifier;
            let action: fn() -> Box<dyn Action> = match qualifier {
                Qualifier::DoubleQuote => || Box::new(TextToColumnsQualifierDouble),
                Qualifier::SingleQuote => || Box::new(TextToColumnsQualifierSingle),
                Qualifier::None => || Box::new(TextToColumnsQualifierNone),
            };
            list = list.child(
                div()
                    .id(match qualifier {
                        Qualifier::DoubleQuote => "ttc-qual-double",
                        Qualifier::SingleQuote => "ttc-qual-single",
                        Qualifier::None => "ttc-qual-none",
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(rem_px(8.0))
                    .rounded_sm()
                    .text_sm()
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(
                        selected && keyboard_focus(&wizard.qualifier_focus, window, cx),
                        |row| row.shadow(focus_ring(theme)),
                    )
                    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
                    .child(radio_circle(selected, theme))
                    .child(label),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.qualifier")),
            )
            .child(list)
            .into_any_element()
    }

    fn render_text_step_two_fixed(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step2.set_widths")))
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
        let characters: Vec<char> = wizard.preview.longest_line.chars().collect();
        let cells = characters.len() + 1;
        let focused = keyboard_focus(&wizard.ruler_focus, window, cx);
        let mut ruler = h_flex()
            .id("ttc-ruler-cells")
            .w_full()
            .overflow_x_scroll()
            .track_scroll(&wizard.ruler_scroll)
            .font_family("monospace")
            .text_xs()
            .pb(rem_px(2.0));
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
                    .flex()
                    .flex_col()
                    .items_center()
                    .w(rem_px(14.0))
                    .flex_none()
                    .rounded_sm()
                    .when(wizard.caret == index && focused, |cell| {
                        cell.shadow(focus_ring(theme))
                    })
                    .when(selected, |cell| {
                        cell.child(div().text_color(theme.primary).child("\u{25be}"))
                    })
                    .when(is_break, |cell| {
                        cell.child(
                            div()
                                .w(rem_px(if selected { 3.0 } else { 2.0 }))
                                .h(rem_px(14.0))
                                .bg(if selected {
                                    theme.primary
                                } else {
                                    muted(theme)
                                }),
                        )
                    })
                    .child(div().text_color(muted(theme)).child(character))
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
                    .text_color(muted(theme))
                    .child(t!("ttc.step2.ruler_help")),
            )
            .child(
                v_flex()
                    .id("ttc-ruler")
                    .key_context("TextColumnsRuler")
                    .track_focus(&wizard.ruler_focus)
                    .role(Role::Group)
                    .aria_label(t!("ttc.step2.ruler_help"))
                    .child(ruler),
            )
            .into_any_element()
    }
}
