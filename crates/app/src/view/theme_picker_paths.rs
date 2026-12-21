use std::time::Duration;

use gpui_kit::{Focusable, TestAppContext, px};
use zenkai_agent::preferences::{DarkTheme, LightTheme, ThemeChoice};

use super::harness::Harness;
use super::pane_focus_paths::{in_grid, numbers, pane, press_f6_until};
use super::title_bar::PickerPlace;
use crate::actions;
use crate::pane_cycle::Pane;
use crate::theme::{self, ThemeRow};

const LIGHT: ThemeChoice = ThemeChoice::Light(LightTheme::ZenkaiLight);
const NORD: ThemeChoice = ThemeChoice::Dark(DarkTheme::Nord);
const PAST_THE_DELAY: Duration = Duration::from_millis(120);

fn on_screen(app: &mut Harness<'_>) -> ThemeChoice {
    app.update_app(|cx| theme::shown(cx))
}

fn highlighted(app: &mut Harness<'_>) -> Option<ThemeRow> {
    app.update(|workspace, _| {
        let picker = workspace.theme_picker.as_ref().expect("the picker is open");
        picker.preview.highlighted()
    })
}

fn picker_is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.theme_picker.is_some())
}

// The test window has no settings file, so the theme on screen is set by hand and the picker
// takes it as the kept one.
fn open_with(app: &mut Harness<'_>, kept: ThemeChoice) {
    app.update_app(|cx| theme::show(kept, cx));
    app.dispatch(actions::SelectTheme);
    assert!(picker_is_open(app));
}

#[gpui_kit::test]
fn it_opens_under_its_button_on_the_theme_in_use_and_nothing_is_moved(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.update_app(|cx| theme::show(NORD, cx));
    app.click_center("theme-button");
    assert_eq!(highlighted(&mut app), Some(ThemeRow::Fixed(NORD)));
    assert!(app.drawn_bounds("theme-footer-OnKept").is_some());
    let button = app
        .drawn_bounds("theme-button")
        .expect("the button is drawn");
    let panel = app.drawn_bounds("command-overlay").expect("it is drawn");
    assert_eq!(panel.right(), button.right());
    assert_eq!(panel.origin.y, px(38.0));
    assert_eq!(panel.size.width, px(336.0));
    app.advance(PAST_THE_DELAY);
    assert_eq!(on_screen(&mut app), NORD);
}

#[gpui_kit::test]
fn all_the_rows_fit_in_a_window_of_680_and_the_rows_have_the_drawn_heights(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    app.resize(1280.0, 680.0);
    open_with(&mut app, NORD);
    let panel = app.drawn_bounds("command-overlay").expect("it is drawn");
    let footer = app
        .drawn_bounds("theme-footer-OnKept")
        .expect("the footer is drawn");
    // 44 for the system row, 15 rows of 30, two headings of 28 and 4 around the list.
    let list = 44.0 + 15.0 * 30.0 + 2.0 * 28.0 + 8.0;
    let above = f32::from(footer.origin.y - panel.origin.y);
    assert!((above - list - 34.0).abs() <= 4.0, "{above} for {list}");
    assert!(panel.bottom() <= px(680.0), "{panel:?}");
}

#[test]
fn a_short_window_shortens_the_list_and_a_narrow_one_moves_it_to_the_edge() {
    let place = |width, height| PickerPlace::in_window(gpui_kit::size(width, height));
    assert!(place(1280.0, 800.0).under_its_button);
    assert!(place(720.0, 800.0).under_its_button);
    assert!(!place(719.0, 800.0).under_its_button);
    assert_eq!(place(320.0, 800.0).width, 304.0);
    assert_eq!(place(800.0, 500.0).list_height, 500.0 - 38.0 - 76.0 - 8.0);
}

#[gpui_kit::test]
fn a_narrow_window_puts_the_picker_8_px_from_its_edge(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.resize(420.0, 560.0);
    open_with(&mut app, NORD);
    let panel = app.drawn_bounds("command-overlay").expect("it is drawn");
    assert_eq!(panel.right(), px(412.0));
    assert!(panel.bottom() <= px(552.0), "{panel:?}");
}

#[gpui_kit::test]
fn a_theme_is_tried_on_after_a_moment_on_its_row_and_escape_puts_the_kept_one_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    app.press("up");
    assert_ne!(highlighted(&mut app), Some(ThemeRow::Fixed(NORD)));
    assert!(app.drawn_bounds("theme-footer-Trying").is_some());
    assert_eq!(on_screen(&mut app), NORD);
    app.advance(Duration::from_millis(60));
    assert_eq!(on_screen(&mut app), NORD);
    app.advance(Duration::from_millis(60));
    assert_eq!(on_screen(&mut app), ThemeChoice::Dark(DarkTheme::Dracula));
    app.press("escape");
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), NORD);
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn crossing_the_list_shows_only_the_row_it_stops_on(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    for _ in 0..3 {
        app.press("up");
        app.advance(Duration::from_millis(50));
        assert_eq!(on_screen(&mut app), NORD);
    }
    app.advance(Duration::from_millis(60));
    assert_eq!(on_screen(&mut app), ThemeChoice::Dark(DarkTheme::OneDark));
}

#[gpui_kit::test]
fn enter_keeps_the_highlighted_theme_without_waiting(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    app.press("up");
    app.press("enter");
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), ThemeChoice::Dark(DarkTheme::Dracula));
    app.advance(PAST_THE_DELAY);
    assert_eq!(on_screen(&mut app), ThemeChoice::Dark(DarkTheme::Dracula));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn a_search_highlights_its_first_match_and_one_escape_leaves_with_the_kept_theme(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    app.type_text("latte");
    app.advance(PAST_THE_DELAY);
    let latte = ThemeChoice::Light(LightTheme::CatppuccinLatte);
    assert_eq!(on_screen(&mut app), latte);
    app.press("escape");
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), NORD);
}

#[gpui_kit::test]
fn typing_light_lists_every_light_theme_and_nothing_else(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    app.type_text("light");
    let matched = app.update(|workspace, cx| {
        let picker = workspace.theme_picker.as_ref().expect("the picker is open");
        picker.state.read(cx).matched_count()
    });
    assert_eq!(matched, 5);
    assert_eq!(highlighted(&mut app), Some(ThemeRow::Fixed(LIGHT)));
}

#[gpui_kit::test]
fn a_search_without_a_match_puts_the_kept_theme_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    app.type_text("l");
    app.advance(PAST_THE_DELAY);
    assert_ne!(on_screen(&mut app), NORD);
    app.type_text("zz");
    app.advance(PAST_THE_DELAY);
    assert_eq!(highlighted(&mut app), None);
    assert!(app.drawn_bounds("theme-footer-NothingFound").is_some());
    assert_eq!(on_screen(&mut app), NORD);
    app.press("enter");
    assert!(picker_is_open(&mut app));
}

#[gpui_kit::test]
fn the_shortcut_again_or_another_overlay_ends_the_trial(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    for leave in ["ctrl-alt-t", "ctrl-shift-p"] {
        open_with(&mut app, NORD);
        app.press("up");
        app.advance(PAST_THE_DELAY);
        assert_ne!(on_screen(&mut app), NORD);
        app.press(leave);
        assert!(!picker_is_open(&mut app), "{leave}");
        assert_eq!(on_screen(&mut app), NORD, "{leave}");
        app.update_in_window(|workspace, window, cx| workspace.close_palette(window, cx));
    }
}

#[gpui_kit::test]
fn the_theme_button_opens_the_picker_from_the_keyboard(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::TitleBar);
    app.press("tab");
    app.press("tab");
    assert_eq!(app.rings_drawn(), 1);
    app.press("enter");
    assert!(picker_is_open(&mut app));
    let focused = app.update_in_window(|workspace, window, cx| {
        let picker = workspace.theme_picker.as_ref().expect("the picker is open");
        picker.state.focus_handle(cx).contains_focused(window, cx)
    });
    assert!(focused);
}
