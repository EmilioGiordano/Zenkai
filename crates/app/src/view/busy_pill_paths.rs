use std::time::Duration;

use gpui_kit::{Pixels, Point, TestAppContext, point, px};

use super::harness::Harness;
use super::pane_focus_paths::numbers;
use crate::open_loads::OpenId;

const TIP_SHOWS_OR_HIDES: Duration = Duration::from_secs(1);

fn start_open(app: &mut Harness<'_>) -> OpenId {
    let open = app.update(|workspace, cx| {
        cx.notify();
        workspace.open_loads.start_cancellable("big.xlsx".into()).0
    });
    app.settle();
    open
}

fn finish_open(app: &mut Harness<'_>, open: OpenId) {
    app.update(|workspace, cx| {
        cx.notify();
        workspace.open_loads.finish(open)
    });
    app.advance(TIP_SHOWS_OR_HIDES);
}

fn quads(app: &mut Harness<'_>) -> usize {
    app.settle();
    app.update_in(|_, window, _| window.painted_quads().len())
}

fn rest_on(app: &mut Harness<'_>, position: Point<Pixels>) {
    app.move_mouse_to(position);
    app.advance(TIP_SHOWS_OR_HIDES);
}

// The open ends with the pointer still, so no mouse event tells the tooltip to go.
#[gpui_kit::test]
fn the_tooltip_of_the_cancel_button_goes_when_the_open_ends(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    let open = start_open(&mut app);
    let cancel = app
        .drawn_bounds("cancel-open")
        .expect("the pill has its cancel button")
        .center();
    finish_open(&mut app, open);
    rest_on(&mut app, cancel);
    let nothing_open = quads(&mut app);

    let open = start_open(&mut app);
    let without_tooltip = quads(&mut app);
    rest_on(&mut app, cancel + point(px(1.0), px(0.0)));
    assert!(
        quads(&mut app) > without_tooltip,
        "the button shows no tooltip"
    );

    finish_open(&mut app, open);
    assert!(app.drawn_bounds("cancel-open").is_none());
    assert_eq!(quads(&mut app), nothing_open, "the tooltip stays");
}
