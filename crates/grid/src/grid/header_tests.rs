use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, TestAppContext, VisualTestContext, point, px, size,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

use super::edge_drag::Edge;
use super::{Axis, Grid, GridEvent, HEADER_HEIGHT, SheetView};

fn open(cx: &mut TestAppContext) -> (Entity<Grid>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (grid, cx) = cx.add_window_view(|_, cx| Grid::new("headers".into(), cx));
    grid.update_in(cx, |grid, _, cx| {
        grid.bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1280.0), px(800.0)),
        };
        grid.reset(SheetView::default(), cx);
    });
    (grid, cx)
}

fn columns(first: &str, last: &str) -> Range {
    Range::parse_a1(&format!("{first}1:{last}1048576")).unwrap()
}

fn rows(first: u32, last: u32) -> Range {
    Range::parse_a1(&format!("A{first}:XFD{last}")).unwrap()
}

fn over_column(grid: &Grid, name: &str) -> Point<Pixels> {
    let col = CellPos::parse_a1(&format!("{name}1")).unwrap().col;
    let right = grid.col_right(col).unwrap();
    point(
        px(right - grid.layout.col_width(col) / 2.0),
        px(HEADER_HEIGHT / 2.0),
    )
}

fn over_row(grid: &Grid, number: u32) -> Point<Pixels> {
    let row = RowIdx::clamped(i64::from(number) - 1);
    let bottom = grid.row_bottom(row).unwrap();
    point(
        px(grid.row_header() / 2.0),
        px(bottom - grid.layout.row_height(row) / 2.0),
    )
}

fn over_cell(grid: &Grid, a1: &str) -> Point<Pixels> {
    let pos = CellPos::parse_a1(a1).unwrap();
    let right = grid.col_right(pos.col).unwrap();
    let bottom = grid.row_bottom(pos.row).unwrap();
    point(
        px(right - grid.layout.col_width(pos.col) / 2.0),
        px(bottom - grid.layout.row_height(pos.row) / 2.0),
    )
}

fn at(
    grid: &Entity<Grid>,
    cx: &mut VisualTestContext,
    find: impl Fn(&Grid) -> Point<Pixels>,
) -> Point<Pixels> {
    grid.update_in(cx, |grid, _, _| find(grid))
}

fn press(
    grid: &Entity<Grid>,
    cx: &mut VisualTestContext,
    position: Point<Pixels>,
    modifiers: Modifiers,
) {
    grid.update_in(cx, |grid, window, cx| {
        let event = MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };
        grid.on_mouse_down(&event, window, cx);
    });
}

fn drag_to(grid: &Entity<Grid>, cx: &mut VisualTestContext, position: Point<Pixels>) {
    grid.update_in(cx, |grid, window, cx| {
        let event = MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        };
        grid.on_mouse_move(&event, window, cx);
    });
}

fn release(grid: &Entity<Grid>, cx: &mut VisualTestContext) {
    grid.update_in(cx, |grid, window, cx| {
        let event = MouseUpEvent {
            button: MouseButton::Left,
            position: Point::default(),
            modifiers: Modifiers::default(),
            click_count: 1,
        };
        grid.on_mouse_up(&event, window, cx);
    });
}

fn ctrl() -> Modifiers {
    Modifiers {
        control: true,
        platform: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

fn areas(grid: &Entity<Grid>, cx: &mut VisualTestContext) -> Vec<Range> {
    grid.update_in(cx, |grid, _, _| grid.selected_areas())
}

fn active(grid: &Entity<Grid>, cx: &mut VisualTestContext) -> CellPos {
    grid.update_in(cx, |grid, _, _| grid.selection().active)
}

#[gpui_kit::test]
fn dragging_across_column_headers_selects_one_area_and_the_pointer_can_enter_the_grid(
    cx: &mut TestAppContext,
) {
    let (grid, cx) = open(cx);
    let from = at(&grid, cx, |grid| over_column(grid, "B"));
    press(&grid, cx, from, Modifiers::default());
    let to = at(&grid, cx, |grid| over_column(grid, "E"));
    drag_to(&grid, cx, to);
    assert_eq!(areas(&grid, cx), vec![columns("B", "E")]);
    assert_eq!(active(&grid, cx), CellPos::parse_a1("B1").unwrap());
    let inside = at(&grid, cx, |grid| over_cell(grid, "D9"));
    drag_to(&grid, cx, inside);
    assert_eq!(areas(&grid, cx), vec![columns("B", "D")]);
    release(&grid, cx);
    drag_to(&grid, cx, to);
    assert_eq!(
        areas(&grid, cx),
        vec![columns("B", "D")],
        "a released drag stays put"
    );
}

#[gpui_kit::test]
fn a_reset_during_a_header_drag_ends_the_drag(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let from = at(&grid, cx, |grid| over_column(grid, "B"));
    press(&grid, cx, from, Modifiers::default());
    grid.update_in(cx, |grid, _, cx| grid.reset(SheetView::default(), cx));
    let to = at(&grid, cx, |grid| over_column(grid, "E"));
    drag_to(&grid, cx, to);
    assert_eq!(areas(&grid, cx), vec![Range::single(CellPos::default())]);
}

#[gpui_kit::test]
fn dragging_across_row_headers_selects_the_rows(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let from = at(&grid, cx, |grid| over_row(grid, 2));
    press(&grid, cx, from, Modifiers::default());
    let to = at(&grid, cx, |grid| over_row(grid, 5));
    drag_to(&grid, cx, to);
    assert_eq!(areas(&grid, cx), vec![rows(2, 5)]);
    assert_eq!(active(&grid, cx), CellPos::parse_a1("A2").unwrap());
}

#[gpui_kit::test]
fn ctrl_click_adds_areas_and_the_active_cell_is_in_the_one_added_last(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let first = at(&grid, cx, |grid| over_column(grid, "B"));
    press(&grid, cx, first, Modifiers::default());
    let end = at(&grid, cx, |grid| over_column(grid, "C"));
    drag_to(&grid, cx, end);
    release(&grid, cx);
    let second = at(&grid, cx, |grid| over_column(grid, "F"));
    press(&grid, cx, second, ctrl());
    release(&grid, cx);
    assert_eq!(areas(&grid, cx), vec![columns("F", "F"), columns("B", "C")]);
    assert_eq!(active(&grid, cx), CellPos::parse_a1("F1").unwrap());
    let again = at(&grid, cx, |grid| over_column(grid, "C"));
    press(&grid, cx, again, ctrl());
    release(&grid, cx);
    assert_eq!(
        areas(&grid, cx),
        vec![columns("C", "C"), columns("F", "F"), columns("B", "C")]
    );
}

#[gpui_kit::test]
fn ctrl_drag_adds_the_dragged_range_and_keeps_the_others(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let first = at(&grid, cx, |grid| over_row(grid, 1));
    press(&grid, cx, first, Modifiers::default());
    release(&grid, cx);
    let start = at(&grid, cx, |grid| over_row(grid, 4));
    press(&grid, cx, start, ctrl());
    let end = at(&grid, cx, |grid| over_row(grid, 6));
    drag_to(&grid, cx, end);
    release(&grid, cx);
    assert_eq!(areas(&grid, cx), vec![rows(4, 6), rows(1, 1)]);
}

#[gpui_kit::test]
fn shift_click_drops_the_other_areas_and_extends_from_the_active_cell(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let first = at(&grid, cx, |grid| over_column(grid, "B"));
    press(&grid, cx, first, Modifiers::default());
    release(&grid, cx);
    let second = at(&grid, cx, |grid| over_column(grid, "E"));
    press(&grid, cx, second, ctrl());
    release(&grid, cx);
    let target = at(&grid, cx, |grid| over_column(grid, "G"));
    press(&grid, cx, target, shift());
    release(&grid, cx);
    assert_eq!(areas(&grid, cx), vec![columns("E", "G")]);
}

#[gpui_kit::test]
fn a_press_on_a_resize_grip_resizes_and_never_selects(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let edge = at(&grid, cx, |grid| {
        let col = CellPos::parse_a1("B1").unwrap().col;
        point(px(grid.col_right(col).unwrap()), px(HEADER_HEIGHT / 2.0))
    });
    let before = areas(&grid, cx);
    press(&grid, cx, edge, ctrl());
    assert!(grid.update_in(cx, |grid, _, _| grid.edge_drag.is_some()));
    release(&grid, cx);
    assert_eq!(areas(&grid, cx), before);
}

#[gpui_kit::test]
fn a_click_on_the_edge_of_a_line_below_the_drag_minimum_keeps_its_exact_size(
    cx: &mut TestAppContext,
) {
    let (grid, cx) = open(cx);
    let resizes = Rc::new(Cell::new(0));
    let seen = Rc::clone(&resizes);
    cx.update(|_, cx| {
        cx.subscribe(&grid, move |_, event: &GridEvent, _| {
            if matches!(event, GridEvent::LinesResized { .. }) {
                seen.set(seen.get() + 1);
            }
        })
        .detach();
    });
    let (column, row) = (ColIdx::clamped(1), RowIdx::clamped(1));
    let mut view = SheetView::default();
    let layout = Arc::make_mut(&mut view.layout);
    layout.set_col_width(column, 3.0);
    layout.set_row_height(row, 2.0);
    grid.update_in(cx, |grid, _, cx| grid.reset(view, cx));
    // Past the edge, where the line before it is out of reach.
    let past = 3.0;
    let column_edge = at(&grid, cx, |grid| {
        point(
            px(grid.col_right(column).unwrap() + past),
            px(HEADER_HEIGHT / 2.0),
        )
    });
    let row_edge = at(&grid, cx, |grid| {
        point(
            px(grid.row_header() / 2.0),
            px(grid.row_bottom(row).unwrap() + past),
        )
    });
    let sizes = |grid: &Grid| {
        (
            grid.layout.col_width(column),
            grid.layout.row_height(row),
            grid.edge_drag.map(|drag| drag.edge),
        )
    };
    for (edge, line) in [
        (column_edge, Edge::Column(column)),
        (row_edge, Edge::Row(row)),
    ] {
        for moves in 0..2 {
            press(&grid, cx, edge, Modifiers::default());
            for _ in 0..moves {
                drag_to(&grid, cx, edge);
            }
            let held = grid.update_in(cx, |grid, _, _| sizes(grid));
            assert_eq!(held, (3.0, 2.0, Some(line)), "{moves} moves");
            release(&grid, cx);
            let released = grid.update_in(cx, |grid, _, _| sizes(grid));
            assert_eq!(released, (3.0, 2.0, None), "{moves} moves");
        }
    }
    cx.run_until_parked();
    assert_eq!(resizes.get(), 0);

    press(&grid, cx, column_edge, Modifiers::default());
    drag_to(&grid, cx, column_edge + point(px(1.0), px(0.0)));
    release(&grid, cx);
    cx.run_until_parked();
    let dragged = grid.update_in(cx, |grid, _, _| grid.layout.col_width(column));
    assert_eq!((dragged, resizes.get()), (super::MIN_COLUMN_WIDTH, 1));
}

#[gpui_kit::test]
fn a_press_on_a_resize_grip_draws_the_grid_again_to_show_the_size(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let edge = at(&grid, cx, |grid| {
        let right = grid.col_right(ColIdx::clamped(1)).unwrap();
        point(px(right), px(HEADER_HEIGHT / 2.0))
    });
    // The first press also moves the focus to the grid.
    press(&grid, cx, edge, Modifiers::default());
    release(&grid, cx);
    cx.run_until_parked();
    let draws = Rc::new(Cell::new(0));
    let seen = Rc::clone(&draws);
    cx.update(|_, cx| {
        cx.observe(&grid, move |_, _| seen.set(seen.get() + 1))
            .detach();
    });
    press(&grid, cx, edge, Modifiers::default());
    cx.run_until_parked();
    assert!(grid.update_in(cx, |grid, _, _| grid.edge_drag.is_some()));
    assert_ne!(draws.get(), 0);
}

#[gpui_kit::test]
fn a_header_press_with_the_format_painter_armed_ignores_ctrl_and_paints_one_range(
    cx: &mut TestAppContext,
) {
    let (grid, cx) = open(cx);
    let first = at(&grid, cx, |grid| over_column(grid, "B"));
    press(&grid, cx, first, Modifiers::default());
    release(&grid, cx);
    grid.update_in(cx, |grid, _, cx| {
        grid.set_format_painter(super::PainterMode::Armed, cx)
    });
    let second = at(&grid, cx, |grid| over_column(grid, "E"));
    press(&grid, cx, second, ctrl());
    assert_eq!(areas(&grid, cx), vec![columns("E", "E")]);
}

#[gpui_kit::test]
fn selecting_a_column_then_a_row_by_ctrl_click_keeps_both(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let column = at(&grid, cx, |grid| over_column(grid, "B"));
    press(&grid, cx, column, Modifiers::default());
    release(&grid, cx);
    let row = at(&grid, cx, |grid| over_row(grid, 3));
    press(&grid, cx, row, ctrl());
    release(&grid, cx);
    assert_eq!(areas(&grid, cx), vec![rows(3, 3), columns("B", "B")]);
}

#[gpui_kit::test]
fn the_copy_frames_follow_every_copied_area_until_they_are_cleared(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let frames = [columns("B", "C"), columns("F", "F")];
    grid.update_in(cx, |grid, _, cx| grid.set_marquee(&frames, cx));
    assert_eq!(grid.update_in(cx, |grid, _, _| grid.marquee.len()), 2);
    grid.update_in(cx, |grid, _, cx| grid.set_marquee(&[], cx));
    assert!(grid.update_in(cx, |grid, _, _| grid.marquee.is_empty()));
}

#[gpui_kit::test]
fn selecting_several_whole_lines_by_range_does_not_scroll_along_their_axis(
    cx: &mut TestAppContext,
) {
    let (grid, cx) = open(cx);
    grid.update_in(cx, |grid, _, cx| {
        grid.scroll_to(Axis::Vertical, 100, cx);
        grid.select_ranges(&[columns("B", "C"), columns("F", "F")], cx);
    });
    assert_eq!(
        grid.update_in(cx, |grid, _, _| grid.top),
        RowIdx::clamped(100)
    );
    grid.update_in(cx, |grid, _, cx| {
        grid.scroll_to(Axis::Horizontal, 5, cx);
        grid.select_ranges(&[rows(3, 4), rows(9, 9)], cx);
    });
    assert_eq!(
        grid.update_in(cx, |grid, _, _| grid.left),
        ColIdx::clamped(5)
    );
}

#[gpui_kit::test]
fn a_click_on_a_border_without_movement_leaves_the_layout_shared(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let view = SheetView::default();
    let shared = Arc::clone(&view.layout);
    grid.update_in(cx, |grid, _, cx| grid.reset(view, cx));
    let column_border = at(&grid, cx, |grid| {
        let col = ColIdx::clamped(1);
        point(px(grid.col_right(col).unwrap()), px(HEADER_HEIGHT / 2.0))
    });
    let row_border = at(&grid, cx, |grid| {
        let bottom = grid.row_bottom(RowIdx::clamped(1)).unwrap();
        point(px(grid.row_header() / 2.0), px(bottom))
    });
    for border in [column_border, row_border] {
        press(&grid, cx, border, Modifiers::default());
        assert!(grid.update_in(cx, |grid, _, _| grid.edge_drag.is_some()));
        drag_to(&grid, cx, border);
        release(&grid, cx);
        grid.update_in(cx, |grid, _, _| {
            assert!(grid.edge_drag.is_none());
            assert!(Arc::ptr_eq(&grid.layout, &shared));
        });
    }
}
