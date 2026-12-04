use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::Wizard;
use super::text_columns_model::Kind;
use super::text_columns_widgets::muted;
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

const SCROLL_STEP: f32 = 48.0;

fn clamp_pixels(value: Pixels, low: Pixels, high: Pixels) -> Pixels {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

pub(super) fn scroll_by(handle: &ScrollHandle, columns: f32, rows: f32) {
    let offset = handle.offset();
    let reach = handle.max_offset();
    let x = clamp_pixels(
        offset.x - px(columns * SCROLL_STEP),
        px(0.0) - reach.x,
        px(0.0),
    );
    let y = clamp_pixels(
        offset.y - px(rows * SCROLL_STEP),
        px(0.0) - reach.y,
        px(0.0),
    );
    handle.set_offset(point(x, y));
}

impl Workspace {
    pub(super) fn render_text_preview(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .font_family("monospace")
            .text_xs()
            .text_color(theme.foreground);
        for row in wizard.preview.rows.iter() {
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
            for (index, piece) in row.pieces.iter().enumerate() {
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
        let has_kept = wizard.preview.rows.iter().any(|row| !row.is_text);
        let scroll = wizard.preview_scroll.clone();
        let focused = keyboard_focus(&wizard.preview_focus, window, cx);
        let label = if wizard.preview.failed {
            t!("ttc.preview.unavailable")
        } else if wizard.kind == Kind::FixedWidth && wizard.breaks.is_empty() {
            t!("ttc.preview.fixed_no_breaks")
        } else {
            t!("ttc.preview")
        };
        v_flex()
            .gap_1()
            .mt(rem_px(8.0))
            .p(rem_px(8.0))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(div().text_xs().text_color(muted(theme)).child(label))
            .child(
                div()
                    .id("ttc-preview-region")
                    .role(Role::Region)
                    .aria_label(t!("ttc.preview"))
                    .track_focus(&wizard.preview_focus)
                    .track_scroll(&wizard.preview_scroll)
                    .max_h(rem_px(140.0))
                    .overflow_scroll()
                    .rounded_sm()
                    .when(focused, |region| region.shadow(focus_ring(theme)))
                    .on_key_down(move |event: &KeyDownEvent, _, cx| {
                        let (columns, lines) = match event.keystroke.key.as_str() {
                            "left" => (-1.0, 0.0),
                            "right" => (1.0, 0.0),
                            "up" => (0.0, -1.0),
                            "down" => (0.0, 1.0),
                            _ => return,
                        };
                        scroll_by(&scroll, columns, lines);
                        cx.stop_propagation();
                    })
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
