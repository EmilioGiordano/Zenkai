use gpui_kit::{Bounds, FocusHandle, Pixels, TestAppContext, point, px, size};

use super::harness::Harness;
use super::pane_focus_paths::{focused, in_grid, numbers, pane, press_f6_until};
use super::title_bar::{CommandField, PalettePlace};
use crate::actions;
use crate::pane_cycle::Pane;

fn palette_is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.palette.is_some())
}

fn drawn(app: &mut Harness<'_>, selector: &'static str) -> Bounds<Pixels> {
    app.drawn_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn field_handle(app: &mut Harness<'_>) -> FocusHandle {
    app.update(|workspace, _| workspace.panes.title_bar.field.clone())
}

fn focus_the_field(app: &mut Harness<'_>) {
    in_grid(app);
    press_f6_until(app, Pane::TitleBar);
    app.press("tab");
    let field = field_handle(app);
    assert!(app.is_focused(&field));
}

#[test]
fn the_field_gives_up_its_shortcut_under_1000_and_its_label_under_720() {
    let at = CommandField::for_width;
    assert_eq!(at(1000.0), CommandField::WithShortcut);
    assert_eq!(at(999.0), CommandField::LabelOnly);
    assert_eq!(at(720.0), CommandField::LabelOnly);
    assert_eq!(at(719.0), CommandField::Icon);
}

#[test]
fn the_palette_narrows_with_the_window_and_hangs_under_the_bar_when_the_field_is_an_icon() {
    let place = |width| PalettePlace::in_window(size(width, 800.0));
    let top_and_width = |width| (place(width).top, place(width).width);
    assert_eq!(top_and_width(1280.0), (3.0, 560.0));
    assert_eq!(top_and_width(800.0), (3.0, 560.0));
    assert_eq!(top_and_width(720.0), (3.0, 500.0));
    assert_eq!(top_and_width(640.0), (38.0, 560.0));
    assert_eq!(top_and_width(420.0), (38.0, 404.0));
}

#[test]
fn the_list_of_the_palette_stays_inside_a_short_window() {
    let list = |height| PalettePlace::in_window(size(1280.0, height)).list_height;
    assert_eq!(list(800.0), 420.0);
    assert_eq!(list(300.0), 300.0 - 3.0 - 38.0 - 8.0);
    assert_eq!(list(60.0), 96.0);
}

#[gpui_kit::test]
fn a_click_on_the_field_opens_the_palette_over_it_and_escape_returns_to_the_sheet(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    let field = drawn(&mut app, "command-field");
    assert_eq!(field.size, size(px(360.0), px(25.0)));
    assert_eq!(field.origin, point(px(460.0), px(4.0)));

    app.click_center("command-field");
    assert!(palette_is_open(&mut app));
    let palette = drawn(&mut app, "command-overlay");
    assert_eq!(palette.origin, point(px(360.0), px(3.0)));
    assert_eq!(palette.size.width, px(560.0));

    app.press("escape");
    assert!(!palette_is_open(&mut app));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn the_open_palette_takes_the_clicks_on_the_title_bar_under_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::TogglePalette);
    let palette = drawn(&mut app, "command-overlay");
    let search = point(palette.center().x, palette.origin.y + px(18.0));
    app.mouse_press_at(search, 1);
    app.mouse_release_at(search, 1);
    assert!(palette_is_open(&mut app));
    app.type_text("zoom");
    let query = app.update(|workspace, cx| {
        let state = workspace.palette.as_ref().expect("the palette is open");
        state.read(cx).query(cx)
    });
    assert_eq!(query, "zoom");

    let beside = point(px(200.0), px(16.0));
    app.mouse_press_at(beside, 1);
    app.mouse_release_at(beside, 1);
    assert!(!palette_is_open(&mut app));
}

#[gpui_kit::test]
fn enter_and_space_on_the_field_open_the_palette(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    for key in ["enter", "space"] {
        focus_the_field(&mut app);
        app.press(key);
        assert!(palette_is_open(&mut app), "{key}");
        app.press("escape");
        assert!(!palette_is_open(&mut app), "{key}");
    }
}

#[gpui_kit::test]
fn tab_walks_the_controls_of_the_title_bar_and_wraps_at_both_ends(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    app.press("shift-f6");
    assert_eq!(pane(&mut app), Some(Pane::TitleBar));
    let first = focused(&mut app);
    let mut walked = vec![first.clone()];
    loop {
        app.press("tab");
        assert_eq!(pane(&mut app), Some(Pane::TitleBar));
        let now = focused(&mut app);
        if now == first {
            break;
        }
        assert!(walked.len() < 10, "the walk never came back round");
        walked.push(now);
    }
    assert_eq!(walked.len(), 3);
    assert!(walked[1] == Some(field_handle(&mut app)));
    app.press("shift-tab");
    assert!(focused(&mut app) == walked[2]);
}

#[gpui_kit::test]
fn a_press_on_the_title_bar_leaves_the_focus_in_the_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    let bar = point(px(300.0), px(16.0));
    app.mouse_press_at(bar, 1);
    app.mouse_release_at(bar, 1);
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn the_field_draws_its_ring_for_the_keyboard_only(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    focus_the_field(&mut app);
    assert_eq!(app.rings_drawn(), 1);
    app.set_input_mode(crate::focus_ring::InputMode::Pointer);
    assert_eq!(app.rings_drawn(), 0);
}

#[gpui_kit::test]
fn a_narrower_window_keeps_the_focus_on_the_field_while_it_becomes_an_icon(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    focus_the_field(&mut app);
    let field = field_handle(&mut app);
    for (width, expected) in [(800.0, 220.0), (640.0, 32.0), (420.0, 32.0)] {
        app.resize(width, 560.0);
        assert_eq!(drawn(&mut app, "command-field").size.width, px(expected));
        assert!(app.is_focused(&field), "{width}");
    }
    app.press("enter");
    let palette = drawn(&mut app, "command-overlay");
    assert_eq!(palette.origin, point(px(8.0), px(38.0)));
    assert_eq!(palette.size.width, px(404.0));
}

#[gpui_kit::test]
fn a_long_name_ends_before_the_field_at_every_width(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.update(|workspace, cx| {
        let document = workspace
            .documents
            .active_mut()
            .expect("a workbook is open");
        document.path = Some(format!("{}.xlsx", "Regional sales report ".repeat(12)).into());
        cx.notify();
    });
    for width in [1280.0, 1000.0, 800.0, 720.0, 640.0, 420.0] {
        app.resize(width, 700.0);
        let name = drawn(&mut app, "document-name");
        let field = drawn(&mut app, "command-field");
        assert!(name.size.width > px(100.0), "{width}: {name:?}");
        assert!(name.right() <= field.left(), "{width}: {name:?} {field:?}");
        assert!(field.right() < px(width), "{width}: {field:?}");
    }
}
