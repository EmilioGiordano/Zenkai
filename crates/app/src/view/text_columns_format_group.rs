use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{ColumnFormat, ImportDateOrder};
use zenkai_i18n::t;

use super::Workspace;
use super::remove_duplicates_warning::{radio_circle, toggled};
use super::text_columns::{Wizard, date_orders, order_label};
use super::text_columns_widgets::muted;
use crate::actions::{
    TextToColumnsFormatDate, TextToColumnsFormatGeneral, TextToColumnsFormatSkip,
    TextToColumnsFormatText,
};
use crate::focus_ring::focus_ring;
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_format_group(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let selected = wizard.selected_format();
        let order = wizard.order(wizard.selected_column);
        let date_enabled = selected == ColumnFormat::Date(order);
        let formats = [
            ColumnFormat::General,
            ColumnFormat::Text,
            ColumnFormat::Date(order),
            ColumnFormat::Skip,
        ];
        let current = formats
            .iter()
            .position(|format| *format == selected)
            .unwrap_or(0);
        let mut group = v_flex()
            .id("ttc-format")
            .key_context("TextColumnsFormat")
            .track_focus(&wizard.format_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("ttc.format"))
            .gap_1()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let at = match event.keystroke.key.as_str() {
                    "up" | "left" => current.checked_sub(1),
                    "down" | "right" => (current + 1 < formats.len()).then_some(current + 1),
                    _ => return,
                };
                if let Some(next) = at {
                    this.text_set_format(formats[next], cx);
                }
                cx.stop_propagation();
            }));
        for (format, label) in [
            (ColumnFormat::General, t!("ttc.format.general")),
            (ColumnFormat::Text, t!("ttc.format.text")),
            (ColumnFormat::Date(order), t!("ttc.format.date")),
            (ColumnFormat::Skip, t!("ttc.format.skip")),
        ] {
            let is_selected = selected == format;
            let action: fn() -> Box<dyn Action> = match format {
                ColumnFormat::General => || Box::new(TextToColumnsFormatGeneral),
                ColumnFormat::Text => || Box::new(TextToColumnsFormatText),
                ColumnFormat::Date(_) => || Box::new(TextToColumnsFormatDate),
                ColumnFormat::Skip => || Box::new(TextToColumnsFormatSkip),
            };
            group = group.child(
                div()
                    .id(match format {
                        ColumnFormat::General => "ttc-format-general",
                        ColumnFormat::Text => "ttc-format-text",
                        ColumnFormat::Date(_) => "ttc-format-date",
                        ColumnFormat::Skip => "ttc-format-skip",
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .text_sm()
                    .role(Role::RadioButton)
                    .aria_toggled(toggled(is_selected))
                    .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
                    .child(radio_circle(is_selected, theme))
                    .child(label),
            );
        }
        let mut date_row = h_flex().items_center().gap_2();
        let mut order_list = v_flex()
            .id("ttc-date-order")
            .role(Role::ListBox)
            .aria_label(t!("ttc.format.date_order.name"));
        for candidate in date_orders().iter() {
            let is_selected = *candidate == order;
            order_list = order_list.child(
                div()
                    .id(match candidate {
                        ImportDateOrder::Mdy => "ttc-order-mdy",
                        ImportDateOrder::Dmy => "ttc-order-dmy",
                        ImportDateOrder::Ymd => "ttc-order-ymd",
                        ImportDateOrder::Myd => "ttc-order-myd",
                        ImportDateOrder::Dym => "ttc-order-dym",
                        ImportDateOrder::Ydm => "ttc-order-ydm",
                    })
                    .px(rem_px(8.0))
                    .rounded_sm()
                    .text_sm()
                    .role(Role::ListBoxOption)
                    .aria_selected(is_selected)
                    .when(is_selected, |row| row.aria_active_descendant())
                    .when(!date_enabled, |row| row.opacity(0.45))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let order = *candidate;
                        this.text_set_order(order, cx)
                    }))
                    .child(order_label(*candidate).to_string()),
            );
        }
        if date_enabled {
            date_row = date_row.child(
                div()
                    .id("ttc-date-order-wrap")
                    .track_focus(&wizard.date_order_focus)
                    .rounded_sm()
                    .when(wizard.date_order_focus.is_focused(window), |wrapper| {
                        wrapper.shadow(focus_ring(theme))
                    })
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        match event.keystroke.key.as_str() {
                            "up" | "left" => {
                                this.text_step_order(-1, cx);
                            }
                            "down" | "right" => {
                                this.text_step_order(1, cx);
                            }
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .child(order_list),
            );
        } else {
            date_row = date_row.child(order_list);
        }
        let examples = wizard.general_examples();
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.format")),
            )
            .child(group)
            .child(date_row)
            .when(
                selected == ColumnFormat::General && !examples.is_empty(),
                |formats| {
                    formats.child(div().text_xs().text_color(muted(theme)).child(
                        t!("ttc.format.general_note", examples = examples.join(", ")).to_string(),
                    ))
                },
            )
            .into_any_element()
    }
}
