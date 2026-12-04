use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::ColumnFormat;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::Wizard;
use super::text_columns_combo::Combo;
use super::text_columns_widgets::{group_box, legend, muted, plain_radio};
use crate::actions::{
    TextToColumnsFormatDate, TextToColumnsFormatGeneral, TextToColumnsFormatSkip,
    TextToColumnsFormatText,
};
use crate::focus_ring::keyboard_focus;

impl Workspace {
    // The four formats are one Tab stop and the arrows pick; the date order is a stop of its
    // own, and only while Date is the picked format.
    pub(super) fn render_text_format_group(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let selected = wizard.selected_format();
        let order = wizard.order(wizard.selected_column);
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
        let ring = keyboard_focus(&wizard.format_focus, window, cx);
        let focus = wizard.format_focus.clone();
        let examples = &wizard.examples;
        let radio = |format: ColumnFormat,
                     id: &'static str,
                     label: &'static str,
                     action: fn() -> Box<dyn Action>| {
            plain_radio(
                id,
                selected == format,
                ring && selected == format,
                label,
                theme,
                action,
            )
        };
        group_box(theme)
            .id("ttc-format")
            .key_context("TextColumnsFormat")
            .track_focus(&wizard.format_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("ttc.format"))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !focus.is_focused(window) {
                    return;
                }
                let at = match event.keystroke.key.as_str() {
                    "up" | "left" => current.checked_sub(1),
                    "down" | "right" => (current + 1 < formats.len()).then_some(current + 1),
                    _ => return,
                };
                if let Some(next) = at {
                    this.text_set_format(formats[next], cx);
                }
                cx.stop_propagation();
            }))
            .child(legend(t!("ttc.format"), theme))
            .child(radio(
                ColumnFormat::General,
                "ttc-format-general",
                t!("ttc.format.general"),
                || Box::new(TextToColumnsFormatGeneral),
            ))
            .child(radio(
                ColumnFormat::Text,
                "ttc-format-text",
                t!("ttc.format.text"),
                || Box::new(TextToColumnsFormatText),
            ))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(radio(
                        ColumnFormat::Date(order),
                        "ttc-format-date",
                        t!("ttc.format.date"),
                        || Box::new(TextToColumnsFormatDate),
                    ))
                    .child(self.text_combo(Combo::DateOrder, wizard, window, cx)),
            )
            .child(radio(
                ColumnFormat::Skip,
                "ttc-format-skip",
                t!("ttc.format.skip"),
                || Box::new(TextToColumnsFormatSkip),
            ))
            .when(
                selected == ColumnFormat::General && !examples.is_empty(),
                |group| {
                    group.child(div().mt_1().text_xs().text_color(muted(theme)).child(
                        t!("ttc.format.general_note", examples = examples.join(", ")).to_string(),
                    ))
                },
            )
            .into_any_element()
    }
}
