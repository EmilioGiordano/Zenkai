mod layout;
mod resizing;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels, Point, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div,
    point, px, size,
};

use super::{CsvPreview, Reading};
use crate::actions::CancelCsvImport;
use crate::entry::FileSeen;
use crate::focus_ring::{InputMode, input_mode, pointer_listener, switch_to, take_rings_drawn};

struct Host {
    preview: Entity<CsvPreview>,
    outside: FocusHandle,
    cancelled: usize,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .on_action(cx.listener(|this, _: &CancelCsvImport, _, _| this.cancelled += 1))
            .child(pointer_listener())
            .child(div().track_focus(&self.outside).size_0())
            .child(self.preview.clone())
    }
}

// The root of the window sets the rem size from the theme font size on every frame, so that
// is where a test chooses the interface scale.
fn init_app(cx: &mut TestAppContext, rem: f32) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::init(cx);
        crate::theme::init(cx);
        crate::interface_scale::init_default(cx);
        crate::focus_ring::init(cx);
        gpui_kit::component::Theme::global_mut(cx).font_size = px(rem);
    });
}

fn open_preview(
    cx: &mut TestAppContext,
    csv: &str,
    window_size: (f32, f32),
    rem: f32,
) -> (AnyWindowHandle, Entity<Host>) {
    init_app(cx, rem);
    let bytes = Arc::new(csv.as_bytes().to_vec());
    let parsed = zenkai_formats::parse_csv(&bytes, None).expect("sample csv parses");
    let reading = Reading::of(parsed);
    cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Default::default(),
                size: size(px(window_size.0), px(window_size.1)),
            })),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let preview = cx.new(|cx| {
                CsvPreview::new(
                    PathBuf::from("sample.csv"),
                    bytes,
                    reading,
                    FileSeen::unknown(),
                    cx,
                )
            });
            let focus = preview.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.new(|cx| Host {
                preview,
                outside: cx.focus_handle(),
                cancelled: 0,
            })
        })
    })
    .expect("the test window opens")
}

fn settle_window(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .expect("the test window is open");
    cx.run_until_parked();
}

fn settled(cx: &mut TestAppContext, window: AnyWindowHandle) {
    settle_window(cx, window);
    settle_window(cx, window);
}

fn preview_of(cx: &mut TestAppContext, host: &Entity<Host>) -> Entity<CsvPreview> {
    host.read_with(cx, |host, _| host.preview.clone())
}

fn bounds_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &'static str,
) -> Bounds<Pixels> {
    VisualTestContext::from_window(window, cx)
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

fn is_drawn(cx: &mut TestAppContext, window: AnyWindowHandle, name: &'static str) -> bool {
    VisualTestContext::from_window(window, cx)
        .debug_bounds(name)
        .is_some()
}

fn press_left(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    VisualTestContext::from_window(window, cx).simulate_mouse_down(
        at,
        gpui_kit::MouseButton::Left,
        Modifiers::default(),
    );
    settle_window(cx, window);
}

fn move_pointer(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    to: Point<Pixels>,
    held: Option<gpui_kit::MouseButton>,
) {
    VisualTestContext::from_window(window, cx).simulate_mouse_move(to, held, Modifiers::default());
    settle_window(cx, window);
}

fn press_key(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| window.press(key, cx))
        .expect("the test window is open");
    settle_window(cx, window);
}

#[gpui_kit::test]
fn a_csv_preview_control_rings_only_in_keyboard_mode(cx: &mut TestAppContext) {
    let (window, host) = open_preview(
        cx,
        "Product,Amount,Code\nPen,12.50,007\n",
        (1280.0, 800.0),
        16.0,
    );
    let settle = |cx: &mut TestAppContext| settle_window(cx, window);

    let rings_drawn = |cx: &mut TestAppContext| -> usize {
        take_rings_drawn();
        settle(cx);
        take_rings_drawn()
    };

    let set_input_mode = |cx: &mut TestAppContext, mode: InputMode| {
        cx.update_window(window, |_, window, cx| switch_to(mode, window, cx))
            .expect("the test window is open");
    };

    settle(cx);

    assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Pointer);
    assert_eq!(
        rings_drawn(cx),
        0,
        "a dialog opened with no key draws no ring"
    );

    let preview = preview_of(cx, &host);
    let stops = preview.read_with(cx, |preview, _| preview.tab_stops());
    assert!(stops > 0);
    for stop in 0..stops {
        press_key(cx, window, "tab");
        assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Keyboard);
        assert!(
            rings_drawn(cx) >= 1,
            "stop {stop} drew no ring in Keyboard mode"
        );

        set_input_mode(cx, InputMode::Pointer);
        assert_eq!(
            rings_drawn(cx),
            0,
            "stop {stop} drew a ring in Pointer mode"
        );
    }

    press_key(cx, window, "tab");
    assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Keyboard);
    assert!(
        rings_drawn(cx) >= 1,
        "Tab brings the ring back in Keyboard mode"
    );

    VisualTestContext::from_window(window, cx)
        .simulate_click(point(px(640.0), px(75.0)), Modifiers::default());
    settle(cx);
    assert_eq!(cx.update(|cx| input_mode(cx)), InputMode::Pointer);
    assert_eq!(rings_drawn(cx), 0, "a click hides the ring");
}
