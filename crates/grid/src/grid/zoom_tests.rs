use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{AppContext, Bounds, Entity, TestAppContext, point, px, size};
use zenkai_types::SheetZoom;

use super::{Grid, GridEvent, SheetView};

struct Setup {
    grid: Entity<Grid>,
    zoom_events: Rc<Cell<usize>>,
}

fn open(cx: &mut TestAppContext, percent: u16) -> Setup {
    cx.update(gpui_kit::init);
    let grid = cx.new(|cx| Grid::new("zoom".into(), cx));
    let zoom_events = Rc::new(Cell::new(0));
    let seen = Rc::clone(&zoom_events);
    cx.update(|cx| {
        cx.subscribe(&grid, move |_, event: &GridEvent, _| {
            if matches!(event, GridEvent::ZoomChanged) {
                seen.set(seen.get() + 1);
            }
        })
        .detach();
    });
    grid.update(cx, |grid, cx| {
        grid.bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1280.0), px(800.0)),
        };
        grid.reset(at(percent), cx);
    });
    Setup { grid, zoom_events }
}

fn at(percent: u16) -> SheetView {
    SheetView {
        zoom: SheetZoom::new(percent).unwrap(),
        ..SheetView::default()
    }
}

fn zoom(setup: &Setup, cx: &mut TestAppContext) -> f32 {
    setup.grid.update(cx, |grid, _| grid.zoom())
}

#[gpui_kit::test]
fn each_sheet_is_shown_at_its_own_zoom_and_showing_it_is_no_change(cx: &mut TestAppContext) {
    let setup = open(cx, 150);
    assert_eq!(zoom(&setup, cx), 1.5);
    let few = setup.grid.update(cx, |grid, _| grid.visible_rows());
    setup.grid.update(cx, |grid, cx| grid.reset(at(75), cx));
    assert_eq!(zoom(&setup, cx), 0.75);
    assert!(setup.grid.update(cx, |grid, _| grid.visible_rows()) > few);
    setup
        .grid
        .update(cx, |grid, cx| grid.update_view(at(400), cx));
    assert_eq!(zoom(&setup, cx), 4.0);
    cx.run_until_parked();
    assert_eq!(setup.zoom_events.get(), 0);
}

#[gpui_kit::test]
fn a_zoom_step_is_told_once_and_one_past_the_end_is_not(cx: &mut TestAppContext) {
    let setup = open(cx, 100);
    setup.grid.update(cx, |grid, cx| {
        for _ in 0..3 {
            grid.set_zoom(grid.zoom() + 0.1, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(zoom(&setup, cx), 1.3);
    assert_eq!(setup.zoom_events.get(), 3);
    setup.grid.update(cx, |grid, cx| {
        grid.set_zoom(9.0, cx);
        grid.set_zoom(9.0, cx);
    });
    cx.run_until_parked();
    assert_eq!(zoom(&setup, cx), 4.0);
    assert_eq!(setup.zoom_events.get(), 4);
}

#[gpui_kit::test]
fn a_sheet_under_the_floor_is_drawn_at_it_and_zooming_out_there_changes_nothing(
    cx: &mut TestAppContext,
) {
    let setup = open(cx, 10);
    assert_eq!(zoom(&setup, cx), 0.5);
    setup
        .grid
        .update(cx, |grid, cx| grid.set_zoom(grid.zoom() - 0.1, cx));
    cx.run_until_parked();
    assert_eq!(zoom(&setup, cx), 0.5);
    assert_eq!(setup.zoom_events.get(), 0);
}
