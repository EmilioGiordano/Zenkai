use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{ColumnFormat, Converted, Spaces};
use zenkai_i18n::t;

use super::Workspace;
use super::size_dialog::{ButtonLook, dialog_button};
use super::text_columns::{Phase, Wizard, order_label};
use super::text_columns_widgets::{TEXT_CONTRAST, field_row, muted};
use crate::actions::TextToColumnsAdvanced;
use crate::contrast::readable;
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_step_three(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step3.select")))
            .child(self.render_text_columns_list(wizard, window, cx))
            .child(self.render_text_format_group(wizard, window, cx))
            .child(self.render_text_destination(wizard, window, cx))
            .when(wizard.extra_columns(), |step| {
                step.child(
                    div()
                        .text_xs()
                        .text_color(muted(theme))
                        .child(t!("ttc.format.extra_columns")),
                )
            })
            .into_any_element()
    }

    fn render_text_columns_list(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let shown = wizard.shown_columns().max(1);
        let mut list = v_flex()
            .id("ttc-columns")
            .key_context("TextColumnsColumns")
            .track_focus(&wizard.columns_focus)
            .role(Role::ListBox)
            .aria_label(t!("ttc.step3.columns_name"));
        for piece in 0..shown {
            let selected = wizard.selected_column == piece;
            let format = wizard.format(piece);
            let header: AnyElement = match format {
                ColumnFormat::General => div()
                    .child(t!("ttc.preview.header.general"))
                    .into_any_element(),
                ColumnFormat::Text => div()
                    .child(t!("ttc.preview.header.text"))
                    .into_any_element(),
                ColumnFormat::Date(order) => div()
                    .child(t!("ttc.preview.header.date", order = order_label(order)))
                    .into_any_element(),
                ColumnFormat::Skip => div()
                    .child(t!("ttc.preview.header.skip"))
                    .into_any_element(),
            };
            let dimmed = format == ColumnFormat::Skip;
            let mut values = h_flex().gap_2();
            for row in wizard.preview.rows.iter() {
                let piece_text = row.pieces.get(piece).map(String::as_str).unwrap_or("");
                let stays_text = match wizard.format(piece) {
                    ColumnFormat::Date(order) => matches!(
                        zenkai_engine::convert(
                            piece_text,
                            ColumnFormat::Date(order),
                            wizard.marks,
                            Spaces::Kept
                        ),
                        Some(Converted::Text(_))
                    ),
                    _ => false,
                };
                let mut cell = div().child(piece_text.to_string());
                if stays_text {
                    cell = cell.child(
                        div()
                            .text_color(muted(theme))
                            .child(t!("ttc.preview.stays_text")),
                    );
                }
                values = values.child(h_flex().gap_1().child(cell));
            }
            let focused = selected && keyboard_focus(&wizard.columns_focus, window, cx);
            list = list.child(
                div()
                    .id(("ttc-column", piece))
                    .p(rem_px(4.0))
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(selected, |row| {
                        row.aria_active_descendant()
                            .border_2()
                            .border_color(theme.primary)
                    })
                    .when(focused, |row| row.shadow(focus_ring(theme)))
                    .when(dimmed, |row| row.opacity(0.6))
                    .on_click(cx.listener(move |this, _, _, cx| this.text_select_column(piece, cx)))
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted(theme))
                            .when(selected, |heading| heading.child("\u{25b8}"))
                            .child(header),
                    )
                    .child(values),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.step3.columns_name")),
            )
            .child(list)
            .when(wizard.all_skipped, |columns| {
                columns.child(
                    div()
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .id("ttc-all-skipped")
                        .role(Role::Alert)
                        .child(t!("ttc.format.all_skipped")),
                )
            })
            .into_any_element()
    }

    fn render_text_destination(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_1()
            .child(field_row(
                t!("ttc.destination"),
                &wizard.destination_text,
                wizard.phase != Phase::Editing,
                window,
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.dest.default")),
            )
            .when(wizard.destination_error.is_some(), |destination| {
                destination.child(
                    div()
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .id("ttc-destination-error")
                        .role(Role::Alert)
                        .child(wizard.destination_error.clone().unwrap_or_default()),
                )
            })
            .when(wizard.destination_error.is_none(), |destination| {
                destination.child(self.render_text_dest_valid(wizard, cx))
            })
            .child(dialog_button(
                ("ttc-advanced", "ttc-advanced-button"),
                t!("ttc.advanced"),
                &wizard.advanced_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(TextToColumnsAdvanced),
            ))
            .into_any_element()
    }

    fn render_text_dest_valid(&self, wizard: &Wizard, cx: &Context<Self>) -> AnyElement {
        match &wizard.destination_valid {
            Some(dest) => div()
                .text_xs()
                .text_color(muted(cx.theme()))
                .child(t!("ttc.dest.valid", dest = dest))
                .into_any_element(),
            None => div().into_any_element(),
        }
    }
}
