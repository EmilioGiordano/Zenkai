use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::Wizard;
use super::text_columns_widgets::{MAX_SHOWN_COLUMNS, muted};
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_preview(&self, wizard: &Wizard, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let label = if !wizard.delimited && wizard.breaks.is_empty() {
            t!("ttc.preview.fixed_no_breaks")
        } else {
            t!("ttc.preview")
        };
        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .font_family("monospace")
            .text_xs()
            .text_color(theme.foreground);
        for row in wizard.preview.iter() {
            if !row.is_text {
                rows = rows.child(
                    h_flex().gap_1().child(div().child(row.text.clone())).child(
                        div()
                            .text_color(muted(theme))
                            .child(t!("ttc.preview.not_text_kept")),
                    ),
                );
                continue;
            }
            let mut line = h_flex().items_center();
            for (index, piece) in row.pieces.iter().take(MAX_SHOWN_COLUMNS).enumerate() {
                if index > 0 {
                    line = line.child(div().w(rem_px(1.0)).flex_none().h_full().bg(muted(theme)));
                }
                line = line.child(div().child(piece.clone()));
            }
            if row.pieces.is_empty() {
                line = line.child(div().child(row.text.clone()));
            }
            rows = rows.child(line);
        }
        let has_kept = wizard.preview.iter().any(|row| !row.is_text);
        v_flex()
            .gap_1()
            .mt(rem_px(8.0))
            .p(rem_px(8.0))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(label.to_string()),
            )
            .child(
                div()
                    .id("ttc-preview-region")
                    .role(Role::Region)
                    .aria_label(t!("ttc.preview"))
                    .child(rows),
            )
            .when(has_kept, |preview| {
                preview.child(
                    div()
                        .text_xs()
                        .text_color(muted(theme))
                        .child(t!("ttc.preview.source_note")),
                )
            })
            .into_any_element()
    }
}
