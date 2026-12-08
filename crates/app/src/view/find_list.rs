use std::ops::Range;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_controls::list_option;
use crate::calm::Calm;
use crate::find::{FindBar, Found, absolute};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

const HEADER_HEIGHT: f32 = 26.0;
const ROW_HEIGHT: f32 = 24.0;
// Eight rows under the header; past that the list scrolls inside.
const MAX_HEIGHT: f32 = 218.0;
const PAGE_ROWS: usize = 8;
// The header and two rows: the list never shrinks below this.
const MIN_HEIGHT: f32 = 74.0;
// Book, Sheet, Name, Cell and Value; Formula takes the rest.
const COLUMN_WIDTHS: [f32; 5] = [150.0, 100.0, 120.0, 64.0, 230.0];
const MONO: &str = "IBM Plex Mono";

#[derive(Clone, Copy)]
pub(super) enum RowMove {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

fn columns<E: ParentElement>(row: E, cells: [Div; 6]) -> E {
    let [book, sheet, name, cell, value, formula] = cells;
    let fixed = [book, sheet, name, cell, value]
        .into_iter()
        .zip(COLUMN_WIDTHS)
        .map(|(cell, width)| cell.w(rem_px(width)).flex_none());
    row.children(fixed).child(formula.flex_1().min_w_0())
}

fn column_cell(text: impl Into<SharedString>) -> Div {
    div()
        .pr(rem_px(10.0))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text.into())
}

impl Workspace {
    // The match at `index` becomes the current one, for the list and Find Next alike.
    fn select_find_row(&mut self, index: usize) -> Option<Found> {
        let results = self.find_bar_mut()?.results.as_mut()?;
        results.list.as_ref()?;
        let found = *results.matches.get(index)?;
        results.current = index;
        Some(found)
    }

    pub(super) fn show_find_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(found) = self.select_find_row(index) {
            self.land_on_match(found, window, cx);
            cx.notify();
        }
    }

    // Enter or a double click: the cell is selected and the grid takes the focus; the list
    // stays open.
    pub(super) fn open_find_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_find_row(index, window, cx);
        let grid = self.grid.focus_handle(cx);
        window.focus(&grid, cx);
    }

    pub(super) fn move_in_find_list(
        &mut self,
        movement: RowMove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((current, count)) = self
            .find_bar()
            .and_then(|bar| bar.results.as_ref())
            .filter(|results| results.list.is_some())
            .map(|results| (results.current, results.matches.len()))
        else {
            return;
        };
        let last = count.saturating_sub(1);
        let index = match movement {
            RowMove::Up => current.saturating_sub(1),
            RowMove::Down => (current + 1).min(last),
            RowMove::PageUp => current.saturating_sub(PAGE_ROWS),
            RowMove::PageDown => (current + PAGE_ROWS).min(last),
            RowMove::First => 0,
            RowMove::Last => last,
        };
        self.show_find_row(index, window, cx);
    }

    fn find_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(document) = self.documents.active() else {
            return Vec::new();
        };
        let Some(results) = document.find.as_ref().and_then(|bar| bar.results.as_ref()) else {
            return Vec::new();
        };
        let Some(list) = &results.list else {
            return Vec::new();
        };
        let calm = Calm::of(cx);
        let sheet_name = |found: &Found| {
            document
                .sheets
                .iter()
                .find(|info| info.id == found.sheet)
                .map(|info| SharedString::from(info.name.clone()))
                .unwrap_or_default()
        };
        let end = range.end.min(list.rows.len());
        let start = range.start.min(end);
        list.rows[start..end]
            .iter()
            .enumerate()
            .map(|(offset, row)| {
                let index = start + offset;
                let line = h_flex()
                    .id(("find-result", index))
                    .role(Role::Row)
                    .aria_selected(index == results.current)
                    .h(rem_px(ROW_HEIGHT))
                    .pl(rem_px(12.0))
                    .pr(rem_px(14.0))
                    .items_center()
                    .text_xs()
                    .text_color(calm.ink)
                    .border_b_1()
                    .border_color(calm.hairline)
                    .cursor_pointer();
                let cells = [
                    column_cell(list.book.clone()),
                    column_cell(sheet_name(&row.found)),
                    column_cell(row.name.clone().unwrap_or_default()),
                    column_cell(absolute(row.found.pos)).font_family(MONO),
                    column_cell(row.value.clone()),
                    column_cell(row.formula.clone().unwrap_or_default()),
                ];
                let line = list_option(line, index == results.current, &calm).on_click(
                    cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 {
                            this.open_find_row(index, window, cx);
                        } else {
                            this.show_find_row(index, window, cx);
                        }
                    }),
                );
                columns(line, cells).into_any_element()
            })
            .collect()
    }

    pub(super) fn render_find_list(
        &self,
        bar: &FindBar,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let results = bar.results.as_ref()?;
        let list = results.list.as_ref()?;
        let calm = Calm::of(cx);
        let count = list.rows.len();
        let content = HEADER_HEIGHT + ROW_HEIGHT * count as f32;
        let height = content.min(MAX_HEIGHT);
        let focus = &bar.focus.results;
        let ring = keyboard_focus(focus, window, cx);
        let header = columns(
            h_flex()
                .h(rem_px(HEADER_HEIGHT))
                .flex_none()
                .pl(rem_px(12.0))
                .pr(rem_px(14.0))
                .items_center()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .bg(calm.table_head_bg)
                .text_color(calm.muted_text)
                .border_b_1()
                .border_color(calm.hairline),
            [
                column_cell(t!("find.col.book")),
                column_cell(t!("find.col.sheet")),
                column_cell(t!("find.col.name")),
                column_cell(t!("find.col.cell")),
                column_cell(t!("find.col.value")),
                column_cell(t!("find.col.formula")),
            ],
        );
        let rows = uniform_list(
            "find-results-rows",
            count,
            cx.processor(|this: &mut Workspace, range: Range<usize>, _, cx| {
                this.find_rows(range, cx)
            }),
        )
        .track_scroll(&list.scroll)
        .flex_1()
        .min_h_0();
        let ring_line = ring.then(|| {
            div()
                .absolute()
                .inset_0()
                .border_2()
                .border_color(calm.focus_border)
        });
        let element = v_flex()
            .id("find-results")
            .role(Role::Grid)
            .aria_label(t!("find.results_name"))
            .track_focus(focus)
            .relative()
            .w_full()
            .h(rem_px(height))
            .min_h(rem_px(height.min(MIN_HEIGHT)))
            .max_h(rem_px(MAX_HEIGHT))
            .flex_shrink(1.0)
            .bg(calm.field_bg)
            .border_t_1()
            .border_color(calm.hairline)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let movement = match event.keystroke.key.as_str() {
                    "up" => RowMove::Up,
                    "down" => RowMove::Down,
                    "pageup" => RowMove::PageUp,
                    "pagedown" => RowMove::PageDown,
                    "home" => RowMove::First,
                    "end" => RowMove::Last,
                    "enter" => {
                        if let Some(current) = this
                            .find_bar()
                            .and_then(|bar| bar.results.as_ref())
                            .map(|results| results.current)
                        {
                            this.open_find_row(current, window, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                this.move_in_find_list(movement, window, cx);
                cx.stop_propagation();
            }))
            .child(header)
            .child(rows)
            .children(ring_line);
        Some(element.into_any_element())
    }
}
