use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{ColumnFormat, Converted, PreviewRow, Spaces};
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Wizard, order_label};
use super::text_columns_widgets::muted;
use crate::focus_ring::{inset_focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;
use crate::scroll_thumb;

const ROW_HEIGHT: f32 = 24.0;
// The table shows this many rows before it scrolls, and draws a few more around them.
const SHOWN_ROWS: usize = 6;
const SPARE_ROWS: usize = 2;
const WIDE_COLUMN: f32 = 72.0;
const MIN_COLUMN: f32 = 48.0;
const ROOMY_COLUMN: f32 = 120.0;
const FEW_COLUMNS: usize = 4;
const GLYPH_WIDTH: f32 = 7.2;
const CELL_PADDING: f32 = 14.0;
const THUMB_ROOM: f32 = 10.0;
const TINT: f32 = 0.2;

pub(super) fn header_text(wizard: &Wizard, column: usize) -> String {
    match wizard.format(column) {
        ColumnFormat::General => t!("ttc.preview.header.general").to_string(),
        ColumnFormat::Text => t!("ttc.preview.header.text").to_string(),
        ColumnFormat::Date(order) => {
            t!("ttc.preview.header.date", order = order_label(order)).to_string()
        }
        ColumnFormat::Skip => t!("ttc.preview.header.skip").to_string(),
    }
}

// The name the live line gives the selected column in full, so a cut header is never the only
// place its format shows.
pub(super) fn format_name(wizard: &Wizard, column: usize) -> String {
    match wizard.format(column) {
        ColumnFormat::Date(order) => {
            t!("ttc.step3.format_date", order = order_label(order)).to_string()
        }
        _ => header_text(wizard, column),
    }
}

fn piece(row: &PreviewRow, column: usize) -> &str {
    match row.pieces.get(column) {
        Some(text) => text,
        None if column == 0 && row.pieces.is_empty() => &row.text,
        None => "",
    }
}

// A table of a few columns fits its text; a wide one gives every column the same room and
// cuts what does not fit.
pub(super) fn column_widths(wizard: &Wizard, result: bool) -> Vec<f32> {
    let shown = wizard.shown_columns().max(1);
    let wide = shown > FEW_COLUMNS;
    (0..shown)
        .map(|column| {
            if wide {
                return WIDE_COLUMN;
            }
            let header = if result {
                header_text(wizard, column).chars().count()
            } else {
                0
            };
            let longest = wizard
                .preview
                .rows
                .iter()
                .filter(|row| row.is_text)
                .map(|row| piece(row, column).chars().count())
                .fold(header, usize::max);
            (longest as f32 * GLYPH_WIDTH + CELL_PADDING).clamp(MIN_COLUMN, ROOMY_COLUMN)
        })
        .collect()
}

// Left of the selected column and its width, so the key that picks it can bring it into view.
pub(super) fn reveal_selected_column(wizard: &Wizard, rem_size: Pixels) {
    let widths = column_widths(wizard, true);
    let selected = wizard.selected_column.min(widths.len() - 1);
    let to_pixels = |width: f32| f32::from(rem_px(width).to_pixels(rem_size));
    let start: f32 = widths[..selected]
        .iter()
        .map(|width| to_pixels(*width))
        .sum();
    let end = start + to_pixels(widths[selected]);
    let view = f32::from(wizard.columns_scroll.bounds().size.width);
    let left = f32::from(-wizard.columns_scroll.offset().x);
    let left = if start < left {
        start
    } else if end > left + view {
        end - view
    } else {
        left
    };
    let offset = wizard.columns_scroll.offset();
    wizard
        .columns_scroll
        .set_offset(point(px(-left.max(0.0)), offset.y));
}

struct CellLook {
    width: f32,
    ring: bool,
    selected: bool,
    skipped: bool,
    header: bool,
}

fn cell(text: String, note: Option<&'static str>, look: &CellLook, theme: &Theme) -> Div {
    let CellLook {
        width,
        ring,
        selected,
        skipped,
        header,
    } = *look;
    let muted_text = muted(theme);
    div()
        .w(rem_px(width))
        .h(rem_px(ROW_HEIGHT))
        .flex_none()
        .px(rem_px(6.0))
        .flex()
        .items_center()
        .gap_1()
        .border_r_1()
        .border_b_1()
        .border_color(theme.border)
        .when(header, |cell| {
            cell.bg(theme.muted).text_xs().text_color(muted_text)
        })
        .when(!header, |cell| cell.font_family("monospace").text_xs())
        .when(header && selected, |cell| {
            cell.border_b_2()
                .border_color(theme.primary)
                .text_color(theme.foreground)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(ring, |cell| cell.shadow(inset_focus_ring(theme)))
        .when(!header && selected, |cell| {
            cell.bg(theme.primary.opacity(TINT))
        })
        .when(skipped, |cell| cell.text_color(muted_text))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .when(skipped && !header, |text| text.line_through())
                .child(text),
        )
        .children(note.map(|note| {
            div()
                .flex_none()
                .text_xs()
                .text_color(muted_text)
                .child(note)
        }))
}

impl Workspace {
    // The rows the pointer or the keyboard can reach; a table of a hundred rows draws a few
    // more than the ones in view, and spacers keep its height.
    pub(super) fn text_table(
        &self,
        wizard: &Wizard,
        result: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let scroll = if result {
            &wizard.columns_scroll
        } else {
            &wizard.preview_scroll
        };
        let widths = column_widths(wizard, result);
        let rows = &wizard.preview.rows;
        let row_pixels = f32::from(rem_px(ROW_HEIGHT).to_pixels(window.rem_size()));
        let scrolled = (f32::from(-scroll.offset().y) / row_pixels).max(0.0) as usize;
        let from = scrolled.saturating_sub(SPARE_ROWS).min(rows.len());
        let to = (scrolled + SHOWN_ROWS + 2 * SPARE_ROWS).min(rows.len());
        let ring = result && keyboard_focus(&wizard.columns_focus, window, cx);
        let look = |column: usize, header: bool| CellLook {
            width: widths[column],
            ring: ring && header && wizard.selected_column == column,
            selected: result && wizard.selected_column == column,
            skipped: result && wizard.format(column) == ColumnFormat::Skip,
            header,
        };
        let mut content = v_flex()
            .flex_none()
            .w(rem_px(widths.iter().sum::<f32>()))
            .pr(rem_px(if scroll.max_offset().y > px(0.0) {
                THUMB_ROOM
            } else {
                0.0
            }))
            .pb(rem_px(if scroll.max_offset().x > px(0.0) {
                THUMB_ROOM
            } else {
                0.0
            }))
            .text_xs();
        if result {
            let mut headers = h_flex();
            for column in 0..widths.len() {
                headers = headers.child(
                    cell(
                        header_text(wizard, column),
                        None,
                        &look(column, true),
                        theme,
                    )
                    .id(("ttc-column", column))
                    .role(Role::ListBoxOption)
                    .aria_selected(wizard.selected_column == column)
                    .when(wizard.selected_column == column, |header| {
                        header.aria_active_descendant()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.text_select_column(column, cx)
                        }),
                    ),
                );
            }
            content = content.child(headers);
        }
        content = content.child(div().h(rem_px(ROW_HEIGHT * from as f32)));
        for row in &rows[from..to] {
            if !row.is_text {
                content = content.child(
                    h_flex()
                        .h(rem_px(ROW_HEIGHT))
                        .items_center()
                        .gap_1()
                        .px(rem_px(6.0))
                        .child(div().child(row.text.clone()))
                        .child(
                            div()
                                .text_color(muted(theme))
                                .child(t!("ttc.preview.not_text_kept")),
                        ),
                );
                continue;
            }
            let mut line = h_flex();
            for column in 0..widths.len() {
                let text = piece(row, column);
                let stays_text = result
                    && matches!(wizard.format(column), ColumnFormat::Date(order)
                    if matches!(
                        zenkai_engine::convert(
                            text,
                            ColumnFormat::Date(order),
                            wizard.marks,
                            Spaces::Kept,
                        ),
                        Some(Converted::Text(_))
                    ));
                let body = cell(
                    text.to_string(),
                    stays_text.then(|| t!("ttc.preview.stays_text")),
                    &look(column, false),
                    theme,
                );
                line = line.child(if result {
                    body.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.text_select_column(column, cx)
                        }),
                    )
                } else {
                    body
                });
            }
            content = content.child(line);
        }
        content.child(div().h(rem_px(ROW_HEIGHT * (rows.len() - to) as f32)))
    }

    // The scrolling frame both tables share: six rows, then a thumb on each axis.
    pub(super) fn text_table_frame(
        &self,
        scroll: &ScrollHandle,
        id: &'static str,
        table: Div,
        result: bool,
        decorate: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let rows = SHOWN_ROWS + usize::from(result);
        let region = div()
            .id(id)
            .track_scroll(scroll)
            .overflow_scroll()
            .max_h(rem_px(ROW_HEIGHT * rows as f32 + 2.0))
            .rounded_sm()
            .child(table);
        div()
            .relative()
            .w_full()
            .min_w_0()
            .border_t_1()
            .border_l_1()
            .border_color(theme.border)
            .child(decorate(region))
            .child(scroll_thumb::overlay_both(
                scroll,
                if result {
                    "ttc-columns-thumb"
                } else {
                    "ttc-preview-thumb"
                },
                theme.muted_foreground,
            ))
    }
}
