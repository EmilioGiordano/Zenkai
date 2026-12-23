use gpui_kit::{BorrowAppContext, Bounds, Focusable, Pixels, TestAppContext, point, px};
use zenkai_agent::preferences::{
    AppearanceSettings, ColorMode, DarkTheme, InterfaceScale, LightTheme, ThemeChoice,
};
use zenkai_agent::settings_file::{self, SettingsPaths};

use super::harness::Harness;
use super::pane_focus_paths::{in_grid, numbers, pane, press_f6_until};
use super::title_bar::PickerPlace;
use crate::actions;
use crate::agent_settings::{self, AgentConfig};
use crate::pane_cycle::Pane;
use crate::theme::{self, ThemeRow};

const LIGHT: ThemeChoice = ThemeChoice::Light(LightTheme::ZenkaiLight);
const NORD: ThemeChoice = ThemeChoice::Dark(DarkTheme::Nord);

fn on_screen(app: &mut Harness<'_>) -> ThemeChoice {
    app.update_app(|cx| theme::shown(cx))
}

fn highlighted(app: &mut Harness<'_>) -> Option<ThemeRow> {
    app.update(|workspace, _| {
        let picker = workspace.theme_picker.as_ref().expect("the picker is open");
        picker.highlighted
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
fn each_arrow_press_shows_its_theme_and_escape_puts_the_kept_one_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    for steps in 1..=3 {
        app.press("up");
        let theme = ThemeChoice::ALL[position(NORD) - steps];
        assert_eq!(highlighted(&mut app), Some(ThemeRow::Fixed(theme)));
        assert_eq!(on_screen(&mut app), theme);
        assert!(app.drawn_bounds("theme-footer-Trying").is_some());
    }
    app.press("escape");
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), NORD);
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn the_window_takes_the_theme_of_each_row_the_pointer_crosses(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    let footer = app
        .drawn_bounds("theme-footer-OnKept")
        .expect("the footer is drawn");
    // The light themes end the list: rows of 30 px, with 4 px between the last and the footer.
    let last_row = footer.origin.y - px(4.0 + 15.0);
    let from_the_last = ThemeChoice::ALL
        .into_iter()
        .rev()
        .filter(|choice| !choice.is_dark());
    for (above, theme) in from_the_last.enumerate() {
        let row = last_row - px(30.0 * above as f32);
        app.move_mouse_to(gpui_kit::point(footer.center().x, row));
        assert_eq!(highlighted(&mut app), Some(ThemeRow::Fixed(theme)));
        assert_eq!(on_screen(&mut app), theme);
    }
    let outside = gpui_kit::point(px(300.0), px(400.0));
    app.mouse_press_at(outside, 1);
    app.mouse_release_at(outside, 1);
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), NORD);
}

#[gpui_kit::test]
fn enter_keeps_the_highlighted_theme(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    app.press("up");
    app.press("enter");
    assert!(!picker_is_open(&mut app));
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
    assert_ne!(on_screen(&mut app), NORD);
    app.type_text("zz");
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

// A window whose settings are really written, already holding these.
fn open_saved<'a>(
    cx: &'a mut TestAppContext,
    folder: &tempfile::TempDir,
    appearance: AppearanceSettings,
) -> (Harness<'a>, SettingsPaths) {
    cx.executor().allow_parking();
    let paths = SettingsPaths {
        folder: folder.path().to_path_buf(),
    };
    let mut app = Harness::open(cx, numbers());
    let in_app = paths.clone();
    app.update_app(|cx| {
        cx.update_global::<AgentConfig, _>(|config, _| config.paths = Some(in_app));
        agent_settings::change(cx, move |settings| settings.appearance = appearance);
    });
    app.settle();
    app.update_app(theme::sync_with_settings);
    assert_eq!(saved(&paths), appearance);
    (app, paths)
}

fn saved(paths: &SettingsPaths) -> AppearanceSettings {
    settings_file::load(&paths.settings())
        .expect("the settings are readable")
        .appearance
}

fn larger_nord() -> AppearanceSettings {
    AppearanceSettings {
        mode: ColorMode::Dark,
        dark_theme: DarkTheme::Nord,
        light_theme: LightTheme::OneLight,
        interface_scale: InterfaceScale::DEFAULT.larger(),
    }
}

#[gpui_kit::test]
fn enter_saves_the_theme_and_the_system_row_gives_it_back_to_the_system(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut app, paths) = open_saved(cx, &folder, larger_nord());
    app.dispatch(actions::SelectTheme);
    app.press("up");
    app.press("enter");
    app.settle();
    let dracula = AppearanceSettings {
        dark_theme: DarkTheme::Dracula,
        ..larger_nord()
    };
    assert_eq!(saved(&paths), dracula);

    app.dispatch(actions::SelectTheme);
    app.type_text("follow");
    assert_eq!(highlighted(&mut app), Some(ThemeRow::System));
    app.press("enter");
    app.settle();
    let system = AppearanceSettings {
        mode: ColorMode::System,
        ..dracula
    };
    assert_eq!(saved(&paths), system);
}

#[gpui_kit::test]
fn a_trial_and_enter_on_the_kept_theme_write_nothing(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut app, paths) = open_saved(cx, &folder, larger_nord());
    std::fs::remove_file(paths.settings()).expect("the settings were written");
    app.dispatch(actions::SelectTheme);
    app.press("up");
    assert_ne!(on_screen(&mut app), NORD);
    assert!(!paths.settings().exists());
    app.press("escape");
    app.dispatch(actions::SelectTheme);
    app.press("enter");
    app.settle();
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), NORD);
    assert!(!paths.settings().exists());
}

#[gpui_kit::test]
fn a_theme_that_changes_elsewhere_during_a_trial_is_the_one_escape_goes_back_to(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut app, paths) = open_saved(cx, &folder, larger_nord());
    app.dispatch(actions::SelectTheme);
    app.press("up");
    let light = AppearanceSettings {
        mode: ColorMode::Light,
        ..larger_nord()
    };
    app.update_app(|cx| {
        agent_settings::change(cx, |settings| settings.appearance.mode = ColorMode::Light)
    });
    app.settle();
    app.update_app(theme::sync_with_settings);
    app.press("escape");
    assert_eq!(
        on_screen(&mut app),
        ThemeChoice::Light(LightTheme::OneLight)
    );
    assert_eq!(saved(&paths), light);
}

#[gpui_kit::test]
fn the_next_theme_follows_the_kept_one_even_during_a_trial(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    for _ in 0..3 {
        app.press("up");
    }
    app.dispatch(actions::ToggleTheme);
    let next = on_screen(&mut app);
    assert_eq!(next, ThemeChoice::ALL[1 + position(NORD)]);
    app.press("escape");
    assert_eq!(on_screen(&mut app), next);
}

fn position(theme: ThemeChoice) -> usize {
    let at = ThemeChoice::ALL.iter().position(|choice| *choice == theme);
    at.expect("every theme is listed")
}

#[gpui_kit::test]
fn a_row_that_appears_under_a_still_pointer_is_not_tried_on(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.update_app(|cx| theme::show(NORD, cx));
    let button = app.drawn_bounds("theme-button").expect("it is drawn");
    let over_a_row = gpui_kit::point(button.center().x, px(200.0));
    app.mouse_press_at(over_a_row, 1);
    app.mouse_release_at(over_a_row, 1);
    app.dispatch(actions::SelectTheme);
    app.settle();
    assert_eq!(highlighted(&mut app), Some(ThemeRow::Fixed(NORD)));
    assert_eq!(on_screen(&mut app), NORD);
}

fn drawn(app: &mut Harness<'_>, selector: &'static str) -> Bounds<Pixels> {
    app.drawn_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

// The theme of the highlighted row is always the one on screen.
fn tried(app: &mut Harness<'_>) -> ThemeChoice {
    let shown = on_screen(app);
    assert_eq!(highlighted(app), Some(ThemeRow::Fixed(shown)));
    shown
}

#[gpui_kit::test]
fn the_wheel_moves_the_list_and_only_a_pointer_that_moves_points_at_a_row(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.resize(1280.0, 400.0);
    open_with(&mut app, NORD);
    let before = drawn(&mut app, "theme-row-Nord");
    app.move_mouse_to(before.center());
    app.wheel_down_over("theme-row-Nord", 2.0);
    app.settle();
    let after = drawn(&mut app, "theme-row-Nord");
    assert!(after.origin.y < before.origin.y, "{before:?} {after:?}");
    assert_eq!(tried(&mut app), NORD);

    app.move_mouse_to(before.center());
    assert_eq!(tried(&mut app), NORD);
    app.move_mouse_to(before.center() + point(px(2.0), px(0.0)));
    assert_ne!(tried(&mut app), NORD);
    assert_eq!(drawn(&mut app, "theme-row-Nord"), after);
}

#[gpui_kit::test]
fn the_arrows_go_on_from_the_highlighted_row_after_the_wheel(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.resize(1280.0, 400.0);
    open_with(&mut app, NORD);
    let pointer = drawn(&mut app, "theme-row-Nord").center();
    app.move_mouse_to(pointer);
    app.wheel_down_over("theme-row-Nord", 20.0);
    assert_eq!(tried(&mut app), NORD);
    app.press("up");
    let dracula = ThemeChoice::Dark(DarkTheme::Dracula);
    assert_eq!(tried(&mut app), dracula);
    let row = drawn(&mut app, "theme-row-Dracula");
    let panel = drawn(&mut app, "command-overlay");
    let footer = drawn(&mut app, "theme-footer-Trying");
    assert!(row.top() >= panel.top() + px(38.0), "{row:?} {panel:?}");
    assert!(row.bottom() <= footer.top(), "{row:?} {footer:?}");
    app.move_mouse_to(pointer);
    assert_eq!(tried(&mut app), dracula);
}

#[gpui_kit::test]
fn a_click_after_the_wheel_keeps_the_row_under_the_still_pointer(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.resize(1280.0, 400.0);
    open_with(&mut app, NORD);
    let pointer = drawn(&mut app, "theme-row-Nord").center();
    app.move_mouse_to(pointer);
    app.wheel_down_over("theme-row-Nord", 2.0);
    app.mouse_press_at(pointer, 1);
    app.mouse_drag_to(pointer + point(px(1.0), px(0.0)));
    app.mouse_release_at(pointer + point(px(1.0), px(0.0)), 1);
    assert!(!picker_is_open(&mut app));
    assert_ne!(on_screen(&mut app), NORD);
}

#[gpui_kit::test]
fn a_small_move_inside_the_row_the_picker_opened_under_tries_it_on(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    let button = drawn(&mut app, "theme-button");
    let over_a_row = point(button.center().x, px(200.0));
    app.move_mouse_to(over_a_row);
    open_with(&mut app, NORD);
    assert_eq!(tried(&mut app), NORD);
    app.move_mouse_to(over_a_row + point(px(2.0), px(0.0)));
    assert_ne!(tried(&mut app), NORD);
}

#[gpui_kit::test]
fn settings_that_change_during_a_trial_take_the_list_to_the_kept_theme(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut app, _) = open_saved(cx, &folder, larger_nord());
    app.dispatch(actions::SelectTheme);
    app.press("up");
    app.update_app(|cx| {
        agent_settings::change(cx, |settings| settings.appearance.mode = ColorMode::Light)
    });
    app.settle();
    app.update_app(theme::sync_with_settings);
    let one_light = ThemeChoice::Light(LightTheme::OneLight);
    assert_eq!(tried(&mut app), one_light);
    assert!(app.drawn_bounds("theme-footer-OnKept").is_some());

    app.press("up");
    let above = ThemeChoice::ALL[position(one_light) - 1];
    assert_eq!(tried(&mut app), above);
    app.press("escape");
    assert_eq!(on_screen(&mut app), one_light);
}

#[gpui_kit::test]
fn the_system_going_dark_and_light_during_a_trial_takes_the_list_with_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::SelectTheme);
    assert_eq!(highlighted(&mut app), Some(ThemeRow::System));
    for (dark, theme) in [
        (true, ThemeChoice::Dark(DarkTheme::ZenkaiDark)),
        (false, LIGHT),
    ] {
        app.press("down");
        app.press("down");
        assert_ne!(on_screen(&mut app), theme);
        app.update_app(|cx| theme::show_for_system(dark, cx));
        assert_eq!(on_screen(&mut app), theme);
        let kept = app.update_app(|cx| theme::kept(cx).row);
        assert_eq!(highlighted(&mut app), Some(kept));
        assert!(app.drawn_bounds("theme-footer-OnKept").is_some());
    }
    assert_eq!(highlighted(&mut app), Some(ThemeRow::System));
    app.press("enter");
    assert!(!picker_is_open(&mut app));
    assert_eq!(on_screen(&mut app), LIGHT);
}

#[gpui_kit::test]
fn a_search_that_hides_the_kept_theme_highlights_nothing_when_a_trial_ends(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::SelectTheme);
    app.type_text("dracula");
    let dracula = ThemeChoice::Dark(DarkTheme::Dracula);
    assert_eq!(tried(&mut app), dracula);
    app.update_app(|cx| theme::show_for_system(false, cx));
    assert_eq!(on_screen(&mut app), LIGHT);
    assert_eq!(highlighted(&mut app), None);
    app.press("down");
    assert_eq!(tried(&mut app), dracula);
}

#[derive(Clone, Copy, Debug)]
enum Input {
    Move,
    Wheel,
    Press,
    Release,
}

// A real window can draw the row of a press and the row of its release in different frames;
// here each event is drawn, so what comes between the two stands for that change.
#[gpui_kit::test]
fn no_order_of_move_wheel_press_and_release_loses_a_click(cx: &mut TestAppContext) {
    use Input::{Move, Press, Release, Wheel};
    let mut app = Harness::open(cx, numbers());
    app.resize(1280.0, 400.0);
    for order in [
        [Move, Wheel, Press, Release],
        [Wheel, Move, Press, Release],
        [Move, Press, Wheel, Release],
        [Wheel, Press, Move, Release],
        [Press, Move, Wheel, Release],
        [Press, Wheel, Move, Release],
    ] {
        app.move_mouse_to(point(px(300.0), px(300.0)));
        open_with(&mut app, NORD);
        let mut pointer = drawn(&mut app, "theme-row-Dracula").center();
        for input in order {
            match input {
                Move => {
                    pointer.x += px(1.0);
                    app.move_mouse_to(pointer);
                }
                Wheel => app.wheel_down_at(pointer, 2.0),
                Press => app.mouse_press_at(pointer, 1),
                Release => app.mouse_release_at(pointer, 1),
            }
        }
        assert!(!picker_is_open(&mut app), "{order:?}");
        if matches!(order[0], Press) {
            let dracula = ThemeChoice::Dark(DarkTheme::Dracula);
            assert_eq!(on_screen(&mut app), dracula, "{order:?}");
        }
    }
}

#[gpui_kit::test]
fn a_press_dragged_to_another_row_keeps_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    open_with(&mut app, NORD);
    let pressed = drawn(&mut app, "theme-row-Dracula").center();
    let released = drawn(&mut app, "theme-row-Nord").center();
    app.mouse_press_at(pressed, 1);
    app.mouse_drag_to(released);
    app.mouse_release_at(released, 1);
    assert!(picker_is_open(&mut app));
    app.press("escape");
    assert_eq!(on_screen(&mut app), NORD);
}
