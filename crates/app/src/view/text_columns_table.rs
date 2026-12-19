use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::scroll::ScrollbarAxis;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{ColumnFormat, Converted, PreviewRow, Spaces};
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Wizard, order_label};
use super::text_columns_widgets::{ROW_HEIGHT, TEXT_CONTRAST};
use crate::calm::Calm;
use crate::contrast::readable;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::scroll_thumb;

const SHOWN_ROWS: usize = 6;
const SPARE_ROWS: usize = 2;
const WIDE_COLUMN: f32 = 72.0;
const MIN_COLUMN: f32 = 48.0;
const ROOMY_COLUMN: f32 = 120.0;
const FEW_COLUMNS: usize = 4;
const GLYPH_WIDTH: f32 = 7.2;
const CELL_PADDING: f32 = 14.0;
const THUMB_ROOM: f32 = 10.0;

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

fn cell(text: String, note: Option<&'static str>, look: &CellLook, calm: &Calm) -> Div {
    let CellLook {
        width,
        ring,
        selected,
        skipped,
        header,
    } = *look;
    let muted_text = if selected {
        readable(
            calm.muted_text,
            calm.secondary_active,
            calm.ink,
            TEXT_CONTRAST,
        )
    } else {
        calm.muted_text
    };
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
        .border_color(calm.hairline)
        .when(header, |cell| {
            cell.bg(calm.table_head_bg).text_xs().text_color(muted_text)
        })
        .when(!header, |cell| cell.font_family("monospace").text_xs())
        .when(selected, |cell| cell.bg(calm.secondary_active))
        .when(header && selected, |cell| {
            cell.relative()
                .text_color(calm.ink)
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(2.0))
                        .bg(calm.ink),
                )
        })
        .when(ring, |cell| cell.shadow(calm.inset_focus()))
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
    pub(super) fn text_table(
        &self,
        wizard: &Wizard,
        result: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let calm = Calm::of(cx);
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
        let right_room = if scroll.max_offset().y > px(0.0) {
            THUMB_ROOM
        } else {
            0.0
        };
        let below_room = if scroll.max_offset().x > px(0.0) {
            THUMB_ROOM
        } else {
            0.0
        };
        let mut content = v_flex()
            .flex_none()
            .w(rem_px(widths.iter().sum::<f32>() + right_room))
            .pb(rem_px(below_room))
            .text_xs()
            .child(div().h(rem_px(ROW_HEIGHT * from as f32)));
        for (offset, row) in rows[from..to].iter().enumerate() {
            let index = from + offset;
            if !row.is_text {
                content = content.child(
                    h_flex()
                        .debug_selector(|| format!("ttc-row-{index}"))
                        .h(rem_px(ROW_HEIGHT))
                        .items_center()
                        .gap_1()
                        .px(rem_px(6.0))
                        .child(div().child(row.text.clone()))
                        .child(
                            div()
                                .text_color(calm.muted_text)
                                .child(t!("ttc.preview.not_text_kept")),
                        ),
                );
                continue;
            }
            let mut line = h_flex().debug_selector(|| format!("ttc-row-{index}"));
            for (column, width) in widths.iter().enumerate() {
                let text = piece(row, column);
                let stays_text = result
                    && matches!(wizard.format(column), ColumnFormat::Date(order)
                    if matches!(
                        zenkai_engine::convert(
                            text,
                            ColumnFormat::Date(order),
                            wizard.marks,
                            wizard.dates,
                            Spaces::Kept,
                        ),
                        Some(Converted::Text(_))
                    ));
                let look = CellLook {
                    width: *width,
                    ring: false,
                    selected: result && wizard.selected_column == column,
                    skipped: result && wizard.format(column) == ColumnFormat::Skip,
                    header: false,
                };
                let body = cell(
                    text.to_string(),
                    stays_text.then(|| t!("ttc.preview.stays_text")),
                    &look,
                    &calm,
                );
                line = line.child(if result {
                    body.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.text_select_column(column, window, cx)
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

    pub(super) fn text_table_headers(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let calm = Calm::of(cx);
        let ring = keyboard_focus(&wizard.columns_focus, window, cx);
        let shift = wizard.columns_scroll.offset().x.min(px(0.0));
        let mut headers = h_flex().flex_none().ml(shift);
        for (column, width) in column_widths(wizard, true).into_iter().enumerate() {
            let selected = wizard.selected_column == column;
            let look = CellLook {
                width,
                ring: ring && selected,
                selected,
                skipped: wizard.format(column) == ColumnFormat::Skip,
                header: true,
            };
            headers = headers.child(
                cell(header_text(wizard, column), None, &look, &calm)
                    .id(("ttc-column", column))
                    .debug_selector(|| format!("ttc-column-{column}"))
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(selected, |header| header.aria_active_descendant())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.text_select_column(column, window, cx)
                        }),
                    ),
            );
        }
        div()
            .overflow_hidden()
            .h(rem_px(ROW_HEIGHT))
            .w_full()
            .child(headers)
    }

    pub(super) fn text_table_frame(
        &self,
        scroll: &ScrollHandle,
        (id, thumb_id): (&'static str, &'static str),
        (headers, table): (Option<Div>, Div),
        decorate: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let calm = Calm::of(cx);
        let region = div()
            .id((id, 1usize))
            .track_scroll(scroll)
            .overflow_scroll()
            .max_h(rem_px(ROW_HEIGHT * SHOWN_ROWS as f32 + 2.0))
            .rounded_sm()
            .child(table);
        decorate(
            v_flex()
                .id(id)
                .w_full()
                .min_w_0()
                .border_t_1()
                .border_l_1()
                .border_color(calm.hairline)
                .bg(calm.field_bg),
        )
        .children(headers)
        .child(div().relative().child(region).child(scroll_thumb::overlay(
            scroll,
            thumb_id,
            ScrollbarAxis::Both,
            theme.muted_foreground,
        )))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Styled;
    use gpui_kit::component::Theme;

    use super::{CellLook, cell};
    use crate::calm::Calm;
    use crate::focus_ring::take_rings_drawn;

    fn header(selected: bool, ring: bool, calm: &Calm) -> gpui_kit::Div {
        let look = CellLook {
            width: 80.0,
            ring,
            selected,
            skipped: false,
            header: true,
        };
        cell("General".to_string(), None, &look, calm)
    }

    #[test]
    fn the_selected_column_is_a_neutral_fill_and_not_the_theme_primary() {
        let calm = Calm::new(&Theme::default(), false);
        let mut selected = header(true, false, &calm);
        assert_eq!(
            selected.style().background,
            Some(calm.secondary_active.into())
        );
        let mut resting = header(false, false, &calm);
        assert_eq!(resting.style().background, Some(calm.table_head_bg.into()));
    }

    #[test]
    fn the_keyboard_ring_of_a_header_is_the_calm_focus_line_drawn_inside_the_cell() {
        let calm = Calm::new(&Theme::default(), false);
        take_rings_drawn();
        let mut resting = header(true, false, &calm);
        assert!(resting.style().box_shadow.is_none());
        assert_eq!(take_rings_drawn(), 0);
        let mut ringed = header(true, true, &calm);
        let layers = ringed.style().box_shadow.clone().unwrap_or_default();
        assert_eq!(layers.len(), 1);
        assert!(layers[0].inset);
        assert_eq!(layers[0].color, calm.focus_border);
        assert_eq!(take_rings_drawn(), 1);
    }
}
