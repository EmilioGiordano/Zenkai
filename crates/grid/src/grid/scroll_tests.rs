use std::sync::Arc;

use gpui_kit::{AppContext, Bounds, Entity, TestAppContext, point, px, size};
use zenkai_types::{CellPos, ColIdx, RowIdx};

use super::{EditMode, Grid, SheetView};
use crate::layout::Layout;
use crate::scrollbar::{Axis, Page, Scroll};

const TRACK: f32 = 500.0;
const ROWS: u32 = 200;
const EVERY: u32 = 5;

fn row(index: u32) -> RowIdx {
    RowIdx::clamped(i64::from(index))
}

fn col(index: u16) -> ColIdx {
    ColIdx::clamped(i64::from(index))
}

// Rows 0, 5, 10, ... of the first 200 stay shown, as a filter that keeps one row in five;
// columns B and D are hidden.
fn filtered_view(frozen_rows: u32, frozen_cols: u16) -> SheetView {
    let mut layout = Layout::default();
    for index in (0..ROWS).filter(|index| index % EVERY != 0) {
        layout.set_row_height(row(index), 0.0);
    }
    for index in [1, 3] {
        layout.set_col_width(col(index), 0.0);
    }
    SheetView {
        used_end: CellPos::new(row(ROWS - 1), col(9)),
        layout: Arc::new(layout),
        frozen_rows,
        frozen_cols,
        ..SheetView::default()
    }
}

fn open(cx: &mut TestAppContext, view: SheetView) -> Entity<Grid> {
    cx.update(gpui_kit::init);
    let grid = cx.new(|cx| Grid::new("scroll".into(), cx));
    grid.update(cx, |grid, cx| {
        grid.bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1280.0), px(800.0)),
        };
        grid.reset(view, cx);
    });
    grid
}

fn scroll_of(grid: &Entity<Grid>, cx: &mut TestAppContext, axis: Axis) -> Scroll {
    grid.update(cx, |grid, _| grid.scroll_of(axis))
}

fn scroll_to(grid: &Entity<Grid>, cx: &mut TestAppContext, axis: Axis, first: u32) {
    grid.update(cx, |grid, cx| grid.scroll_to(axis, first, cx));
}

fn top(grid: &Entity<Grid>, cx: &mut TestAppContext) -> RowIdx {
    grid.update(cx, |grid, _| grid.top)
}

#[gpui_kit::test]
fn a_filtered_sheet_counts_shown_rows_on_its_vertical_bar(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(0, 0));
    let at_top = scroll_of(&grid, cx, Axis::Vertical);
    assert_eq!((at_top.first, at_top.used), (0, ROWS / EVERY));
    scroll_to(&grid, cx, Axis::Vertical, 7);
    assert_eq!(top(&grid, cx), row(7 * EVERY));
    assert_eq!(scroll_of(&grid, cx, Axis::Vertical).first, 7);
}

#[gpui_kit::test]
fn every_shown_row_is_a_position_the_bar_returns_to(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(0, 0));
    for first in 0..ROWS / EVERY {
        scroll_to(&grid, cx, Axis::Vertical, first);
        assert_eq!(top(&grid, cx), row(first * EVERY));
        assert_eq!(scroll_of(&grid, cx, Axis::Vertical).first, first);
    }
}

#[gpui_kit::test]
fn dragging_the_thumb_lands_on_the_row_it_was_grabbed_at(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(2, 0));
    let scrollable = scroll_of(&grid, cx, Axis::Vertical).used - 1;
    for first in 0..=scrollable {
        scroll_to(&grid, cx, Axis::Vertical, first);
        let landed = top(&grid, cx);
        let scroll = scroll_of(&grid, cx, Axis::Vertical);
        let dragged = scroll.first_at(scroll.thumb(TRACK).start, TRACK);
        scroll_to(&grid, cx, Axis::Vertical, dragged);
        assert_eq!(top(&grid, cx), landed);
    }
}

#[gpui_kit::test]
fn paging_the_track_moves_by_shown_rows(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(0, 0));
    let scroll = scroll_of(&grid, cx, Axis::Vertical);
    let target = scroll.paged(Page::Forward);
    assert_eq!(target, scroll.visible - 1);
    scroll_to(&grid, cx, Axis::Vertical, target);
    assert_eq!(top(&grid, cx), row(target * EVERY));
    let back = scroll_of(&grid, cx, Axis::Vertical).paged(Page::Back);
    assert_eq!(back, 0);
}

#[gpui_kit::test]
fn frozen_rows_are_not_positions_of_the_vertical_bar(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(2, 0));
    let at_top = scroll_of(&grid, cx, Axis::Vertical);
    assert_eq!((at_top.first, at_top.used), (0, ROWS / EVERY - 1));
    scroll_to(&grid, cx, Axis::Vertical, 0);
    assert_eq!(top(&grid, cx), row(EVERY));
    scroll_to(&grid, cx, Axis::Vertical, 3);
    assert_eq!(top(&grid, cx), row(4 * EVERY));
    assert_eq!(scroll_of(&grid, cx, Axis::Vertical).first, 3);
}

#[gpui_kit::test]
fn hidden_and_frozen_columns_are_not_positions_of_the_horizontal_bar(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(0, 2));
    let at_left = scroll_of(&grid, cx, Axis::Horizontal);
    assert_eq!((at_left.first, at_left.used), (0, 7));
    scroll_to(&grid, cx, Axis::Horizontal, 2);
    assert_eq!(grid.update(cx, |grid, _| grid.left), col(5));
    assert_eq!(scroll_of(&grid, cx, Axis::Horizontal).first, 2);
}

#[gpui_kit::test]
fn the_horizontal_bar_skips_hidden_columns_without_frozen_ones(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(0, 0));
    assert_eq!(scroll_of(&grid, cx, Axis::Horizontal).used, 8);
    scroll_to(&grid, cx, Axis::Horizontal, 2);
    assert_eq!(grid.update(cx, |grid, _| grid.left), col(4));
}

#[gpui_kit::test]
fn a_sheet_hidden_past_its_frozen_rows_has_nothing_to_scroll(cx: &mut TestAppContext) {
    let mut view = filtered_view(2, 0);
    let layout = Arc::make_mut(&mut view.layout);
    for index in 2..ROWS {
        layout.set_row_height(row(index), 0.0);
    }
    let grid = open(cx, view);
    let scroll = scroll_of(&grid, cx, Axis::Vertical);
    assert_eq!((scroll.first, scroll.used), (0, 0));
    scroll_to(&grid, cx, Axis::Vertical, 0);
    assert_eq!(scroll_of(&grid, cx, Axis::Vertical).first, 0);
}

#[gpui_kit::test]
fn a_position_past_the_last_line_leaves_the_view_where_it_was(cx: &mut TestAppContext) {
    let grid = open(cx, filtered_view(0, 0));
    scroll_to(&grid, cx, Axis::Vertical, 4);
    scroll_to(&grid, cx, Axis::Vertical, u32::MAX);
    assert_eq!(top(&grid, cx), row(4 * EVERY));
}

fn plain_view() -> SheetView {
    SheetView {
        used_end: CellPos::new(row(999), col(9)),
        ..SheetView::default()
    }
}

#[gpui_kit::test]
fn scroll_to_active_brings_the_active_cell_back_without_moving_it(cx: &mut TestAppContext) {
    let grid = open(cx, plain_view());
    let active = CellPos::new(row(500), col(2));
    grid.update(cx, |grid, cx| grid.select(active, active, cx));
    scroll_to(&grid, cx, Axis::Vertical, 0);
    assert_eq!(top(&grid, cx), row(0));
    grid.update(cx, |grid, cx| grid.scroll_to_active(cx));
    let shown = top(&grid, cx);
    assert!(shown > row(0) && shown <= row(500), "top is {shown:?}");
    grid.update(cx, |grid, _| {
        assert_eq!(
            (grid.selection.active, grid.selection.corner),
            (active, active)
        );
    });
}

#[gpui_kit::test]
fn scroll_to_active_does_nothing_while_a_cell_is_edited(cx: &mut TestAppContext) {
    let grid = open(cx, plain_view());
    let active = CellPos::new(row(500), col(2));
    grid.update(cx, |grid, cx| grid.select(active, active, cx));
    scroll_to(&grid, cx, Axis::Vertical, 0);
    grid.update(cx, |grid, cx| {
        grid.begin_edit(active, String::new(), 0, EditMode::Edit, cx);
        grid.scroll_to_active(cx);
    });
    assert_eq!(top(&grid, cx), row(0));
}
