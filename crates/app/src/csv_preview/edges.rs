use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::CsvPreview;
use super::resize::{Choice, Dimensions, Drag, Frame, Handle, Pointing};
use crate::calm::Calm;

const BAND: f32 = 8.0;
const BORDER: f32 = 1.0;
const OUTSIDE: f32 = 4.0;
const CORNER: f32 = 20.0;
const CORNER_INSIDE: f32 = 16.0;
const GRIP: f32 = 12.0;
const GRIP_STROKE: f32 = 1.0;
const GRIP_STEP: f32 = 4.0;
const GRIP_STROKES: u8 = 3;

fn selector(handle: Handle) -> &'static str {
    match handle {
        Handle::Left => "csv-resize-left",
        Handle::Right => "csv-resize-right",
        Handle::Bottom => "csv-resize-bottom",
        Handle::BottomLeft => "csv-resize-bottom-left",
        Handle::BottomRight => "csv-resize-bottom-right",
    }
}

// Three diagonal strokes in the bottom-right corner box, which is the hit box of the grip too.
fn grip(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
            let mut builder = PathBuilder::stroke(px(GRIP_STROKE));
            for stroke in 1..=GRIP_STROKES {
                let reach = GRIP_STEP * f32::from(stroke);
                builder.move_to(at(GRIP, GRIP - reach));
                builder.line_to(at(GRIP - reach, GRIP));
            }
            match builder.build() {
                Ok(path) => window.paint_path(path, color),
                Err(error) => tracing::debug!(%error, "the resize grip could not be drawn"),
            }
        },
    )
    .w(px(GRIP))
    .h(px(GRIP))
}

// Fires while a drag runs, from the window and not from the dialog, so the size keeps
// following the pointer after it leaves the dialog.
fn drag_listener(preview: Entity<CsvPreview>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let moving = preview.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    moving.update(cx, |this, cx| this.drag_to(event, window, cx));
                }
            });
            let releasing = preview.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    releasing.update(cx, |this, cx| this.end_drag(cx));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

fn band(handle: Handle) -> Div {
    let reach = OUTSIDE + BORDER;
    let beside_corner = CORNER_INSIDE - BORDER;
    let edge = div().absolute();
    match handle {
        Handle::Left => edge
            .left(px(-reach))
            .top(px(-BORDER))
            .bottom(px(beside_corner))
            .w(px(BAND)),
        Handle::Right => edge
            .right(px(-reach))
            .top(px(-BORDER))
            .bottom(px(beside_corner))
            .w(px(BAND)),
        Handle::Bottom => edge
            .left(px(beside_corner))
            .right(px(beside_corner))
            .bottom(px(-reach))
            .h(px(BAND)),
        Handle::BottomLeft => edge
            .left(px(-reach))
            .bottom(px(-reach))
            .w(px(CORNER))
            .h(px(CORNER)),
        Handle::BottomRight => edge
            .right(px(-reach))
            .bottom(px(-reach))
            .w(px(CORNER))
            .h(px(CORNER)),
    }
}

fn with_cursor(edge: Div, pointing: Pointing) -> Div {
    match pointing {
        Pointing::EastWest => edge.cursor_ew_resize(),
        Pointing::NorthSouth => edge.cursor_ns_resize(),
        Pointing::NorthWestSouthEast => edge.cursor_nwse_resize(),
        Pointing::NorthEastSouthWest => edge.cursor_nesw_resize(),
    }
}

fn pixels_of(size: Size<Pixels>) -> Dimensions {
    Dimensions {
        width: f32::from(size.width),
        height: f32::from(size.height),
    }
}

impl CsvPreview {
    pub(super) fn window_frame(window: &Window) -> (Frame, f32) {
        let scale = f32::from(window.rem_size()) / 16.0;
        (Frame::of(pixels_of(window.viewport_size()), scale), scale)
    }

    pub(super) fn render_edges(
        &self,
        frame: &Frame,
        calm: &Calm,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut edges: Vec<AnyElement> = Handle::ALL
            .into_iter()
            .filter_map(|handle| {
                let pointing = frame.pointing(handle)?;
                let edge = with_cursor(band(handle), pointing)
                    .debug_selector(|| selector(handle).into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.begin_drag(handle, event, window, cx);
                        }),
                    )
                    .when(handle == Handle::BottomRight, |corner| {
                        corner.child(grip(calm.control_border))
                    });
                Some(edge.into_any_element())
            })
            .collect();
        if self.drag.is_some() {
            edges.push(drag_listener(cx.entity()).into_any_element());
        }
        edges
    }

    fn begin_drag(
        &mut self,
        handle: Handle,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        let (frame, scale) = Self::window_frame(window);
        let before = Choice::at_scale(self.choice, scale);
        self.drag = Some(Drag::begin(
            handle,
            (f32::from(event.position.x), f32::from(event.position.y)),
            frame.size(before, scale),
            before,
        ));
        cx.stop_propagation();
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_drag(cx);
            return;
        }
        let (frame, scale) = Self::window_frame(window);
        let pointer = (f32::from(event.position.x), f32::from(event.position.y));
        self.choice = Some(drag.choice_at(pointer, &frame, scale));
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
    }

    // Esc during a drag puts the size back as it was at the press and keeps the dialog open.
    pub(super) fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.choice = drag.before();
        cx.notify();
        true
    }
}
