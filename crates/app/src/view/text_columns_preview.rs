use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Step, Wizard};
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
    // Step 1 shows the lines as they are; from step 2 on, the table they split into.
    pub(super) fn render_text_preview(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let scroll = wizard.preview_scroll.clone();
        let key_scroll = scroll.clone();
        let focused = keyboard_focus(&wizard.preview_focus, window, cx);
        let caption = if wizard.preview.failed {
            t!("ttc.preview.unavailable")
        } else {
            t!("ttc.preview")
        };
        let content = if wizard.step == Step::One {
            raw_lines(wizard, theme)
        } else {
            self.text_table(wizard, false, window, cx)
        };
        let frame = self.text_table_frame(
            &scroll,
            "ttc-preview-region",
            content,
            false,
            |region| {
                region
                    .role(Role::Region)
                    .aria_label(t!("ttc.preview"))
                    .track_focus(&wizard.preview_focus)
                    .when(focused, |region| region.shadow(focus_ring(theme)))
                    .on_key_down(move |event: &KeyDownEvent, _, cx| {
                        let (columns, lines) = match event.keystroke.key.as_str() {
                            "left" => (-1.0, 0.0),
                            "right" => (1.0, 0.0),
                            "up" => (0.0, -1.0),
                            "down" => (0.0, 1.0),
                            _ => return,
                        };
                        scroll_by(&key_scroll, columns, lines);
                        cx.stop_propagation();
                    })
            },
            cx,
        );
        let has_kept = wizard.preview.rows.iter().any(|row| !row.is_text);
        let no_breaks =
            wizard.kind == Kind::FixedWidth && wizard.breaks.is_empty() && !wizard.preview.failed;
        v_flex()
            .gap_1()
            .p(rem_px(8.0))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(div().text_xs().text_color(muted(theme)).child(caption))
            .child(frame)
            .when(no_breaks, |preview| {
                preview.child(
                    div()
                        .text_xs()
                        .text_color(muted(theme))
                        .child(t!("ttc.preview.fixed_hint")),
                )
            })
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

fn raw_lines(wizard: &Wizard, theme: &Theme) -> Div {
    let mut lines = v_flex()
        .gap_1()
        .p(rem_px(2.0))
        .font_family("monospace")
        .text_xs()
        .text_color(theme.foreground);
    for row in wizard.preview.rows.iter() {
        lines = lines.child(if row.is_text {
            div().whitespace_nowrap().child(row.text.clone())
        } else {
            div().child(
                h_flex().gap_1().child(div().child(row.text.clone())).child(
                    div()
                        .text_color(muted(theme))
                        .child(t!("ttc.preview.not_text_kept")),
                ),
            )
        });
    }
    lines
}
