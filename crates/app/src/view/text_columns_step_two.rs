use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Qualifier;
use zenkai_i18n::t;

use super::Workspace;
use super::remove_duplicates_warning::radio_circle;
use super::text_columns::Wizard;
use super::text_columns_widgets::{check_row, field_row, muted};
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_step_two(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        if wizard.delimited {
            self.render_text_step_two_delimited(wizard, window, cx)
        } else {
            self.render_text_step_two_fixed(wizard, window, cx)
        }
    }

    fn render_text_step_two_delimited(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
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
                    .role(Role::Group)
                    .aria_label(t!("ttc.delimiters"))
                    .child(check_row(
                        "ttc-tab",
                        &wizard.tab_focus,
                        wizard.tab,
                        t!("ttc.delim.tab"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsTab),
                    ))
                    .child(check_row(
                        "ttc-semicolon",
                        &wizard.semicolon_focus,
                        wizard.semicolon,
                        t!("ttc.delim.semicolon"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsSemicolon),
                    ))
                    .child(check_row(
                        "ttc-comma",
                        &wizard.comma_focus,
                        wizard.comma,
                        t!("ttc.delim.comma"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsComma),
                    ))
                    .child(check_row(
                        "ttc-space",
                        &wizard.space_focus,
                        wizard.space,
                        t!("ttc.delim.space"),
                        window,
                        cx,
                        || Box::new(crate::actions::TextToColumnsSpace),
                    ))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(check_row(
                                "ttc-other-check",
                                &wizard.other_check_focus,
                                wizard.other_on,
                                t!("ttc.delim.other"),
                                window,
                                cx,
                                || Box::new(crate::actions::TextToColumnsOther),
                            ))
                            .child(field_row(t!("ttc.delim.other"), &wizard.other, window, cx)),
                    ),
            )
            .child(check_row(
                "ttc-consecutive",
                &wizard.consecutive_focus,
                wizard.consecutive,
                t!("ttc.consecutive"),
                window,
                cx,
                || Box::new(crate::actions::TextToColumnsConsecutive),
            ))
            .child(self.render_text_qualifier(wizard, window, cx))
            .child(self.render_text_preview(wizard, cx))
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
                Qualifier::DoubleQuote => || Box::new(crate::actions::TextToColumnsQualifierDouble),
                Qualifier::SingleQuote => || Box::new(crate::actions::TextToColumnsQualifierSingle),
                Qualifier::None => || Box::new(crate::actions::TextToColumnsQualifierNone),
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
                        selected && wizard.qualifier_focus.is_focused(window),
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
            .child(self.render_text_preview(wizard, cx))
            .into_any_element()
    }

    fn render_text_ruler(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let longest = wizard
            .preview
            .iter()
            .filter(|row| row.is_text)
            .map(|row| row.text.chars().count())
            .max()
            .unwrap_or(0)
            .min(64);
        let line: String = wizard
            .preview
            .iter()
            .filter(|row| row.is_text)
            .map(|row| row.text.chars().count())
            .max()
            .and_then(|_| {
                wizard
                    .preview
                    .iter()
                    .filter(|row| row.is_text)
                    .find(|row| row.text.chars().count() >= longest)
                    .map(|row| row.text.clone())
            })
            .unwrap_or_default();
        let chars: Vec<char> = line.chars().take(longest).collect();
        let mut ruler = h_flex()
            .id("ttc-ruler")
            .key_context("TextColumnsRuler")
            .track_focus(&wizard.ruler_focus)
            .role(Role::Group)
            .aria_label(t!("ttc.step2.ruler_help"))
            .font_family("monospace")
            .text_xs()
            .pb(rem_px(2.0))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "left" => this.text_ruler_move(-1, cx),
                    "right" => this.text_ruler_move(1, cx),
                    "insert" | "space" => this.text_ruler_insert(cx),
                    "delete" | "backspace" => this.text_ruler_remove(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }));
        for (index, c) in chars.iter().enumerate() {
            let at = index as u32;
            let is_break = wizard.breaks.contains(&at);
            let selected = wizard.selected_break == Some(at);
            ruler = ruler.child(
                div()
                    .id(("ttc-break", index))
                    .flex()
                    .flex_col()
                    .items_center()
                    .w(rem_px(14.0))
                    .flex_none()
                    .rounded_sm()
                    .when(
                        wizard.caret == index && wizard.ruler_focus.is_focused(window),
                        |cell| cell.shadow(focus_ring(theme)),
                    )
                    .when(is_break, |cell| {
                        cell.child(div().w(rem_px(2.0)).h(rem_px(14.0)).bg(if selected {
                            theme.primary
                        } else {
                            muted(theme)
                        }))
                    })
                    .child(div().text_color(muted(theme)).child(c.to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| this.text_ruler_click(index, cx))),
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
            .child(ruler)
            .into_any_element()
    }
}
