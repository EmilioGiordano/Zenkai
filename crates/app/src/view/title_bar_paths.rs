use gpui_kit::component::button::Button;
use gpui_kit::{Action, Bounds, FocusHandle, Pixels, TestAppContext, point, px, size};

use zenkai_agent::preferences::InterfaceScale;
use zenkai_engine::Workbook;

use super::harness::Harness;
use super::pane_focus_paths::{focused, in_grid, numbers, pane, press_f6_until};
use super::title_bar::{CommandField, PalettePlace, bar_button};
use crate::actions;
use crate::focus_ring::{InputMode, take_lines_given};
use crate::interface_scale;
use crate::pane_cycle::Pane;
use crate::theme;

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
fn the_palette_narrows_only_when_the_window_has_no_room_for_it() {
    let width = |window| PalettePlace::in_window(size(window, 800.0)).width;
    assert_eq!(width(1280.0), 560.0);
    assert_eq!(width(576.0), 560.0);
    assert_eq!(width(420.0), 404.0);
}

#[test]
fn the_list_of_the_palette_stays_inside_a_short_window() {
    let list = |height| PalettePlace::in_window(size(1280.0, height)).list_height;
    assert_eq!(list(800.0), 420.0);
    assert_eq!(list(300.0), 300.0 - 72.0 - 38.0 - 8.0);
    assert_eq!(list(182.0), 64.0);
    assert_eq!(list(60.0), 64.0);
}

#[gpui_kit::test]
fn every_list_ends_inside_a_window_190_high(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.resize(800.0, 190.0);
    for open in [
        actions::TogglePalette.boxed_clone(),
        actions::SearchFiles.boxed_clone(),
        actions::SelectTheme.boxed_clone(),
    ] {
        app.dispatch_boxed(open);
        let panel = drawn(&mut app, "command-overlay");
        assert!(panel.bottom() <= px(190.0), "{panel:?}");
    }
}

#[gpui_kit::test]
fn the_file_search_fits_the_window_as_the_palette_does(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.update(|workspace, _| {
        workspace.recent = (0..20).map(|n| format!("book-{n}.xlsx").into()).collect();
    });
    app.dispatch(actions::SearchFiles);
    let panel = drawn(&mut app, "command-overlay");
    assert_eq!(panel.origin, point(px(360.0), px(72.0)));
    assert_eq!(panel.size.width, px(560.0));
    let search_and_borders = 38.0;
    let height = f32::from(panel.size.height);
    assert!(
        (height - search_and_borders - 420.0).abs() <= 4.0,
        "{height}"
    );

    app.resize(420.0, 300.0);
    let panel = drawn(&mut app, "command-overlay");
    assert_eq!(panel.origin, point(px(8.0), px(72.0)));
    assert_eq!(panel.size.width, px(404.0));
    assert!(panel.bottom() <= px(294.0), "{panel:?}");
}

#[gpui_kit::test]
fn a_long_file_name_leaves_its_folder_inside_the_file_search(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    let file = format!("{}.xlsx", "quarterly ".repeat(20));
    app.update(|workspace, _| {
        workspace.recent = vec![std::path::Path::new("Regional reports").join(file)];
    });
    for width in [1280.0, 420.0] {
        app.resize(width, 560.0);
        app.dispatch(actions::SearchFiles);
        app.type_text("quarterly");
        let panel = drawn(&mut app, "command-overlay");
        let folder = drawn(&mut app, "file-hit-detail");
        assert!(folder.size.width > px(100.0), "{width}: {folder:?}");
        assert!(
            folder.right() < panel.right(),
            "{width}: {folder:?} {panel:?}"
        );
        app.press("escape");
        app.press("escape");
    }
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn a_long_command_name_is_cut_before_its_shortcut_and_still_searched_whole(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    for width in [1280.0, 420.0, 320.0] {
        app.resize(width, 560.0);
        app.dispatch(actions::TogglePalette);
        // The end of "Search files, recent files and sheets (replaces Excel's Flash Fill, Ctrl+E)".
        app.type_text("Excel's Flash Fill, Ctrl+E");
        let panel = drawn(&mut app, "command-overlay");
        let shortcut = drawn(&mut app, "kbd:ctrl-e");
        assert!(
            shortcut.right() <= panel.right() - px(8.0),
            "{width}: {shortcut:?} {panel:?}"
        );
        assert!(
            shortcut.left() > panel.center().x,
            "{width}: {shortcut:?} {panel:?}"
        );
        app.press("escape");
        app.press("escape");
        assert!(!palette_is_open(&mut app));
    }
}

#[gpui_kit::test]
fn a_click_on_the_field_opens_the_palette_where_the_file_search_opens(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    let field = drawn(&mut app, "command-field");
    assert_eq!(field.size, size(px(360.0), px(25.0)));
    assert_eq!(field.origin, point(px(460.0), px(4.0)));

    app.click_center("command-field");
    assert!(palette_is_open(&mut app));
    let palette = drawn(&mut app, "command-overlay");
    assert_eq!(palette.origin, point(px(360.0), px(72.0)));
    assert_eq!(palette.size.width, px(560.0));

    app.press("escape");
    assert!(!palette_is_open(&mut app));
    assert_eq!(pane(&mut app), Some(Pane::Grid));

    app.dispatch(actions::SearchFiles);
    let files = drawn(&mut app, "command-overlay");
    assert_eq!(files.origin, palette.origin);
}

#[gpui_kit::test]
fn a_click_in_the_palette_keeps_it_and_one_on_the_title_bar_closes_it(cx: &mut TestAppContext) {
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
    assert_eq!(walked.len(), 4);
    assert!(walked[1] == Some(field_handle(&mut app)));
    app.press("shift-tab");
    assert!(focused(&mut app) == walked[3]);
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
    assert_eq!(palette.origin, point(px(8.0), px(72.0)));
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

// Clicks a row of the list, which only answers when nothing is painted over it.
fn run_the_first_result(app: &mut Harness<'_>, search: &str) {
    app.type_text(search);
    click_a_row(app, 80.0);
}

fn click_a_row(app: &mut Harness<'_>, below_the_top: f32) {
    let palette = drawn(app, "command-overlay");
    let row = point(palette.center().x, palette.origin.y + px(below_the_top));
    app.mouse_press_at(row, 1);
    app.mouse_release_at(row, 1);
}

#[gpui_kit::test]
fn over_the_csv_preview_the_palette_can_be_clicked_and_escape_returns_to_the_preview(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().expect("a folder");
    let path = directory.path().join("book.csv");
    std::fs::write(&path, "a,b\n1,2\n").expect("the file is written");
    let mut app = Harness::open(cx, Workbook::new_empty().expect("an empty workbook"));
    app.update_in_window(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.settle();
    let preview = app
        .update(|workspace, cx| workspace.csv_preview_focus(cx))
        .expect("the preview is open");

    app.click_center("command-field");
    assert!(palette_is_open(&mut app));
    app.press("escape");
    assert!(app.contains_focus(&preview));

    app.click_center("command-field");
    let shown = app.update(|workspace, _| workspace.sidebar.visible);
    run_the_first_result(&mut app, "show or hide the sidebar");
    assert!(!palette_is_open(&mut app));
    assert_ne!(app.update(|workspace, _| workspace.sidebar.visible), shown);
    assert!(app.contains_focus(&preview));
}

#[gpui_kit::test]
fn over_format_cells_escape_returns_to_the_dialog(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::FormatCells);
    assert!(app.update(|workspace, _| workspace.format_dialog.is_some()));
    let in_the_dialog = focused(&mut app).expect("the dialog holds the focus");
    app.click_center("command-field");
    assert!(palette_is_open(&mut app));
    app.press("escape");
    assert!(!palette_is_open(&mut app));
    assert!(app.is_focused(&in_the_dialog));

    app.click_center("command-field");
    app.dispatch(actions::SelectTheme);
    app.press("escape");
    assert!(app.is_focused(&in_the_dialog));

    let before = app.update_app(|cx| theme::shown(cx));
    app.dispatch(actions::SelectTheme);
    // The second dark theme, under the search, the system row and the heading.
    click_a_row(&mut app, 160.0);
    assert!(app.update(|workspace, _| workspace.theme_picker.is_none()));
    assert_ne!(app.update_app(|cx| theme::shown(cx)), before);
    assert!(app.is_focused(&in_the_dialog));
}

#[gpui_kit::test]
fn tab_never_leaves_an_open_list_so_escape_still_closes_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    for keys in ["ctrl-shift-p", "ctrl-alt-t", "ctrl-e"] {
        app.press(keys);
        let search = focused(&mut app).expect("the search holds the focus");
        for tab in ["tab", "shift-tab"] {
            app.press(tab);
            assert!(app.is_focused(&search), "{keys} {tab}");
        }
        app.press("escape");
        assert!(!app.update(|workspace, _| workspace.an_overlay_is_open()));
        assert_eq!(pane(&mut app), Some(Pane::Grid), "{keys}");
    }
}

#[gpui_kit::test]
fn a_tip_of_the_title_bar_never_shows_over_a_list(cx: &mut TestAppContext) {
    let wait = std::time::Duration::from_secs(1);
    let mut app = Harness::open(cx, numbers());
    app.resize(800.0, 600.0);
    for control in ["command-field", "theme-button"] {
        app.move_mouse_to_center("document-name");
        app.advance(wait);
        app.move_mouse_to_center(control);
        app.advance(wait);
        assert!(app.drawn_bounds("title-bar-tip").is_some(), "{control}");
        app.press("ctrl-shift-p");
        assert!(palette_is_open(&mut app));
        assert!(app.drawn_bounds("title-bar-tip").is_none(), "{control}");
        app.press("escape");

        app.move_mouse_to_center("document-name");
        app.advance(wait);
        app.click_center(control);
        assert!(app.update(|workspace, _| workspace.an_overlay_is_open()));
        app.advance(wait);
        assert!(app.drawn_bounds("title-bar-tip").is_none(), "{control}");
        app.press("escape");
    }
}

#[gpui_kit::test]
fn a_command_that_is_clicked_returns_the_focus_to_the_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.click_center("command-field");
    let shown = app.update(|workspace, _| workspace.sidebar.visible);
    run_the_first_result(&mut app, "show or hide the sidebar");
    assert_ne!(app.update(|workspace, _| workspace.sidebar.visible), shown);
    assert!(!palette_is_open(&mut app));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn a_click_beside_the_palette_returns_the_focus_to_the_sheet(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.click_center("command-field");
    let beside = point(px(200.0), px(500.0));
    app.mouse_press_at(beside, 1);
    app.mouse_release_at(beside, 1);
    assert!(!palette_is_open(&mut app));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn over_the_full_window_chat_escape_leaves_the_keyboard_working(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::ToggleChatFullWindow);
    assert!(app.update(|workspace, _| workspace.chat_fills_window()));
    for _ in 0..2 {
        app.click_center("command-field");
        assert!(palette_is_open(&mut app));
        app.press("escape");
        assert!(!palette_is_open(&mut app));
        assert_eq!(pane(&mut app), Some(Pane::Chat));
    }
    app.press("ctrl-shift-p");
    assert!(palette_is_open(&mut app));
    app.press("escape");

    let field = field_handle(&mut app);
    app.update_in_window(|_, window, cx| window.focus(&field, cx));
    app.press("escape");
    assert_eq!(pane(&mut app), Some(Pane::Chat));
}

#[gpui_kit::test]
fn a_larger_interface_moves_the_breakpoints_and_keeps_the_field_centred(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    let scale = (0..3).fold(InterfaceScale::default(), |scale, _| scale.larger());
    app.update_app(|cx| interface_scale::show_for_test(scale, cx));
    app.resize(1280.0, 800.0);
    let factor = scale.factor();
    assert!(1280.0 / factor < 1000.0, "{factor}");
    let field = drawn(&mut app, "command-field");
    assert!(
        (field.size.width.as_f32() - 220.0 * factor).abs() < 1.0,
        "{field:?}"
    );
    assert!((field.center().x.as_f32() - 640.0).abs() < 1.0, "{field:?}");
}

#[gpui_kit::test]
fn a_button_of_the_bar_gets_its_focus_line_for_the_keyboard_only(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    for (mode, lines) in [(InputMode::Keyboard, 1), (InputMode::Pointer, 0)] {
        app.set_input_mode(mode);
        app.update_app(|cx| {
            take_lines_given();
            bar_button(Button::new("bar"), cx);
            assert_eq!(take_lines_given(), lines, "{mode:?}");
        });
    }
}

#[gpui_kit::test]
fn both_buttons_of_the_interface_size_popup_get_the_focus_line(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    let larger = InterfaceScale::default().larger();
    app.update_app(|cx| interface_scale::show_for_test(larger, cx));
    app.resize(1600.0, 800.0);
    app.set_input_mode(InputMode::Keyboard);
    let closed = app.lines_given();
    app.click_center("interface-size");
    app.set_input_mode(InputMode::Keyboard);
    assert_eq!(app.lines_given(), closed + 2);
}

#[gpui_kit::test]
fn the_field_stays_centred_in_full_screen(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.update_in_window(|_, window, cx| {
        window.toggle_fullscreen();
        cx.notify();
    });
    app.settle();
    let field = drawn(&mut app, "command-field");
    assert_eq!(field.center().x, px(640.0));
}

#[gpui_kit::test]
fn a_dialog_that_opens_while_the_palette_is_open_replaces_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1");
    app.commit_to_selection("2");
    for open in [
        actions::TogglePalette.boxed_clone(),
        actions::SelectTheme.boxed_clone(),
    ] {
        app.dispatch_boxed(open);
        app.press("ctrl-w");
        assert!(!palette_is_open(&mut app));
        assert!(app.update(|workspace, _| workspace.theme_picker.is_none()));
        assert!(app.update(|workspace, _| workspace.close_dialog.is_some()));
        assert!(app.drawn_bounds("command-overlay").is_none());
        assert_eq!(pane(&mut app), None);
        app.press("escape");
        assert!(app.update(|workspace, _| workspace.close_dialog.is_none()));
    }
}

#[gpui_kit::test]
fn without_a_document_escape_leaves_the_keyboard_working(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.press("ctrl-w");
    assert!(app.update(|workspace, _| workspace.documents.active().is_none()));
    app.click_center("command-field");
    assert!(palette_is_open(&mut app));
    app.press("escape");
    app.press("ctrl-shift-p");
    assert!(palette_is_open(&mut app));
}

#[gpui_kit::test]
fn escape_returns_to_the_sessions_list_of_the_full_window_chat(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::ToggleChatFullWindow);
    app.press("ctrl-shift-h");
    let search = focused(&mut app);
    assert!(search.is_some());
    app.click_center("command-field");
    assert!(palette_is_open(&mut app));
    app.press("escape");
    assert!(focused(&mut app) == search);
}
