use gpui_kit::{
    AnyWindowHandle, AppContext, Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px,
};
use gpui_kit::{Entity, VisualTestContext};

use super::{
    Host, bounds_of, is_drawn, move_pointer, open_preview, press_key, press_left, preview_of,
    settle_window, settled,
};
use crate::calm::SHELL_RADIUS;
use crate::csv_preview::fit;

const FILE: &str = "Code,Amount\n0012,1\n12345678901234567890,2\n";

fn dialog_width(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    f32::from(bounds_of(cx, window, "csv-dialog").size.width)
}

fn dialog_height(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    f32::from(bounds_of(cx, window, "csv-dialog").size.height)
}

fn center_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &'static str,
) -> Point<Pixels> {
    bounds_of(cx, window, name).center()
}

fn cancelled(cx: &mut TestAppContext, host: &Entity<Host>) -> usize {
    host.read_with(cx, |host, _| host.cancelled)
}

fn release(cx: &mut TestAppContext, window: AnyWindowHandle, at: Point<Pixels>) {
    VisualTestContext::from_window(window, cx).simulate_mouse_up(
        at,
        MouseButton::Left,
        Modifiers::default(),
    );
    settle_window(cx, window);
}

fn drag_by(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    handle: &'static str,
    by: (f32, f32),
) -> Point<Pixels> {
    let start = center_of(cx, window, handle);
    press_left(cx, window, start);
    let end = point(start.x + px(by.0), start.y + px(by.1));
    move_pointer(cx, window, end, Some(MouseButton::Left));
    end
}

#[gpui_kit::test]
fn dragging_the_right_edge_widens_the_dialog_until_the_button_is_released(cx: &mut TestAppContext) {
    let (window, _host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    assert_eq!(dialog_width(cx, window), 920.0);
    let end = drag_by(cx, window, "csv-resize-right", (50.0, 0.0));
    assert_eq!(dialog_width(cx, window), 1020.0);
    release(cx, window, end);
    move_pointer(cx, window, point(end.x + px(300.0), end.y), None);
    assert_eq!(dialog_width(cx, window), 1020.0);
}

#[gpui_kit::test]
fn escape_during_a_drag_puts_the_size_back_and_keeps_the_import_open(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    drag_by(cx, window, "csv-resize-right", (50.0, 0.0));
    assert_eq!(dialog_width(cx, window), 1020.0);
    press_key(cx, window, "escape");
    assert_eq!(dialog_width(cx, window), 920.0);
    assert_eq!(cancelled(cx, &host), 0);
    let preview = preview_of(cx, &host);
    assert!(preview.read_with(cx, |preview, _| preview.drag.is_none()));
}

#[gpui_kit::test]
fn escape_with_no_drag_still_cancels_the_import(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    press_key(cx, window, "escape");
    assert_eq!(cancelled(cx, &host), 1);
    let end = drag_by(cx, window, "csv-resize-right", (50.0, 0.0));
    release(cx, window, end);
    press_key(cx, window, "escape");
    assert_eq!(cancelled(cx, &host), 2);
    assert_eq!(dialog_width(cx, window), 1020.0);
}

#[gpui_kit::test]
fn a_press_on_a_handle_takes_the_focus_only_from_outside_the_dialog(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    let preview = preview_of(cx, &host);
    let outside = host.read_with(cx, |host, _| host.outside.clone());
    cx.update_window(window, |_, window, cx| window.focus(&outside, cx))
        .expect("the test window is open");
    settled(cx, window);
    let inside = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            preview.read(cx).focus.contains_focused(window, cx)
        })
        .expect("the test window is open")
    };
    assert!(!inside(cx));
    let end = drag_by(cx, window, "csv-resize-bottom", (0.0, 10.0));
    release(cx, window, end);
    assert!(inside(cx));

    let control = preview.read_with(cx, |preview, _| preview.keep_all_stop.clone());
    cx.update_window(window, |_, window, cx| window.focus(&control, cx))
        .expect("the test window is open");
    let end = drag_by(cx, window, "csv-resize-right", (10.0, 0.0));
    release(cx, window, end);
    let on_control = cx
        .update_window(window, |_, window, _| control.is_focused(window))
        .expect("the test window is open");
    assert!(on_control);
}

#[gpui_kit::test]
fn a_window_that_locks_the_height_leaves_only_the_width_to_resize(cx: &mut TestAppContext) {
    let (window, _host) = open_preview(cx, FILE, (1600.0, 900.0), 24.0);
    settled(cx, window);
    assert_eq!(dialog_width(cx, window), 1380.0);
    assert_eq!(dialog_height(cx, window), 828.0);
    assert!(!is_drawn(cx, window, "csv-resize-bottom"));
    assert!(is_drawn(cx, window, "csv-resize-left"));
    let end = drag_by(cx, window, "csv-resize-bottom-right", (40.0, 100.0));
    release(cx, window, end);
    assert_eq!(dialog_width(cx, window), 1460.0);
    assert_eq!(dialog_height(cx, window), 828.0);
}

#[gpui_kit::test]
fn a_window_too_small_for_either_axis_draws_no_handle(cx: &mut TestAppContext) {
    let (window, _host) = open_preview(cx, FILE, (800.0, 680.0), 16.0);
    settled(cx, window);
    for handle in [
        "csv-resize-left",
        "csv-resize-right",
        "csv-resize-bottom",
        "csv-resize-bottom-left",
        "csv-resize-bottom-right",
    ] {
        assert!(!is_drawn(cx, window, handle), "{handle}");
    }
    assert_eq!(dialog_width(cx, window), 752.0);
    assert_eq!(dialog_height(cx, window), 632.0);
}

#[gpui_kit::test]
fn a_release_before_the_next_paint_still_ends_the_drag(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    let at = center_of(cx, window, "csv-resize-right");
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    settle_window(cx, window);
    assert!(preview_of(cx, &host).read_with(cx, |preview, _| preview.drag.is_none()));
    press_key(cx, window, "escape");
    assert_eq!(cancelled(cx, &host), 1);
}

#[gpui_kit::test]
fn the_resize_cursor_covers_the_window_for_the_whole_drag(cx: &mut TestAppContext) {
    let (window, _host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    assert!(!is_drawn(cx, window, "csv-resize-cursor"));
    let end = drag_by(cx, window, "csv-resize-right", (900.0, 0.0));
    assert!(is_drawn(cx, window, "csv-resize-cursor"));
    let layer = bounds_of(cx, window, "csv-resize-cursor");
    assert_eq!(f32::from(layer.size.width), 1600.0);
    assert_eq!(f32::from(layer.size.height), 900.0);
    release(cx, window, end);
    assert!(!is_drawn(cx, window, "csv-resize-cursor"));
}

#[gpui_kit::test]
fn a_change_of_interface_scale_during_a_drag_ends_it(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, FILE, (1600.0, 900.0), 16.0);
    settled(cx, window);
    drag_by(cx, window, "csv-resize-right", (50.0, 0.0));
    cx.update(|cx| gpui_kit::component::Theme::global_mut(cx).font_size = px(20.0));
    settled(cx, window);
    assert!(preview_of(cx, &host).read_with(cx, |preview, _| preview.drag.is_none()));
    assert_eq!(dialog_width(cx, window), 1150.0);
}

#[gpui_kit::test]
fn the_corner_box_stays_clear_of_the_open_button_below_one_hundred_percent(
    cx: &mut TestAppContext,
) {
    let (window, _host) = open_preview(cx, FILE, (1200.0, 800.0), 12.0);
    settled(cx, window);
    let corner = bounds_of(cx, window, "csv-resize-bottom-right");
    let open = bounds_of(cx, window, "csv-footer-open");
    assert!(corner.left() >= open.right() - px(0.5));
    assert!(corner.top() >= open.bottom() - px(0.5));
}

fn many_rows() -> String {
    let rows: Vec<String> = (0..60).map(|row| format!("{row},{row}")).collect();
    format!("Code,Amount\n{}\n", rows.join("\n"))
}

fn rows_shown(cx: &mut TestAppContext, host: &Entity<Host>) -> usize {
    preview_of(cx, host).read_with(cx, |preview, _| preview.rows_shown)
}

fn table_height(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    f32::from(bounds_of(cx, window, "csv-table").size.height)
}

#[gpui_kit::test]
fn a_taller_dialog_shows_more_rows_from_the_height_the_blocks_leave_free(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, &many_rows(), (1600.0, 1000.0), 16.0);
    settled(cx, window);
    let default_rows = rows_shown(cx, &host);
    assert!((10..=14).contains(&default_rows));
    drag_by(cx, window, "csv-resize-bottom", (0.0, 176.0));
    assert_eq!(rows_shown(cx, &host), default_rows + 8);
    assert_eq!(
        table_height(cx, window),
        fit::frame_height(default_rows + 8, 1.0)
    );
}

#[gpui_kit::test]
fn an_empty_file_draws_the_preview_frame_at_the_height_of_its_rows(cx: &mut TestAppContext) {
    let (window, host) = open_preview(cx, &many_rows(), (1600.0, 1000.0), 16.0);
    settled(cx, window);
    let rows = rows_shown(cx, &host);
    assert_eq!(table_height(cx, window), fit::frame_height(rows, 1.0));

    let (window, host) = open_preview(cx, "", (1600.0, 1000.0), 16.0);
    settled(cx, window);
    let empty_rows = rows_shown(cx, &host);
    assert_eq!(table_height(cx, window), fit::frame_height(empty_rows, 1.0));
}

#[gpui_kit::test]
fn the_grip_stays_inside_the_rounded_corner_at_every_interface_scale(cx: &mut TestAppContext) {
    for rem in [12.0, 16.0, 24.0] {
        let (window, _host) = open_preview(cx, FILE, (1700.0, 1000.0), rem);
        settled(cx, window);
        let scale = rem / 16.0;
        let radius = SHELL_RADIUS * scale;
        let dialog = bounds_of(cx, window, "csv-dialog");
        let grip = bounds_of(cx, window, "csv-resize-grip");
        let corner = bounds_of(cx, window, "csv-resize-bottom-right");
        assert!(grip.left() >= corner.left() - px(0.5), "rem {rem}");
        assert!(grip.top() >= corner.top() - px(0.5), "rem {rem}");
        let centre_x = f32::from(dialog.right()) - radius;
        let centre_y = f32::from(dialog.bottom()) - radius;
        let reach = (f32::from(grip.right()) - centre_x).hypot(f32::from(grip.bottom()) - centre_y);
        assert!(
            reach <= radius - 0.75,
            "rem {rem}: the grip corner {grip:?} is {reach} px from the arc centre of a {radius} px radius"
        );
    }
}
