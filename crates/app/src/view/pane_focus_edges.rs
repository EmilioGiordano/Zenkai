use gpui_kit::base::GlobalState;
use gpui_kit::{FocusHandle, Focusable, TestAppContext};

use super::harness::Harness;
use super::pane_focus_paths::{focused, in_grid, numbers, pane, press_f6_until};
use crate::actions;
use crate::focus_ring::InputMode;
use crate::pane_cycle::Pane;

fn show_chat(app: &mut Harness<'_>) {
    app.update_in_window(|workspace, window, cx| {
        workspace.chat_panel(window, cx);
        workspace.chat.open = true;
        cx.notify();
    });
    app.update_in_window(|workspace, window, cx| {
        if let Some(panel) = workspace.chat.panel.clone() {
            panel.update(cx, |panel, cx| panel.focus_composer(window, cx));
        }
    });
}

fn the_palette_holds_the_focus(app: &mut Harness<'_>) -> bool {
    app.update_in_window(|workspace, window, cx| {
        workspace
            .palette
            .as_ref()
            .is_some_and(|state| state.focus_handle(cx).contains_focused(window, cx))
    })
}

fn sidebar_has_the_focus(app: &mut Harness<'_>) -> bool {
    app.update_in_window(|workspace, window, cx| {
        workspace.sidebar.visible && workspace.sidebar.focus.contains_focused(window, cx)
    })
}

fn sidebar_is_shown(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.sidebar.visible)
}

fn close_the_workbook(app: &mut Harness<'_>) {
    app.dispatch(actions::CloseDocument);
    assert!(app.update(|workspace, _| workspace.documents.active().is_none()));
}

#[gpui_kit::test]
fn the_chat_comes_after_the_sheet_tabs_and_escape_leaves_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    show_chat(&mut app);
    assert_eq!(pane(&mut app), Some(Pane::Chat));
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::Chat));
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::TitleBar));
    app.press("shift-f6");
    assert_eq!(pane(&mut app), Some(Pane::Chat));
    app.press("shift-f6");
    assert_eq!(pane(&mut app), Some(Pane::SheetTabs));
    app.press("f6");
    app.press("escape");
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn the_chat_follows_an_open_sidebar_in_the_cycle(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::ToggleSidebar);
    show_chat(&mut app);
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    for expected in [Pane::Sidebar, Pane::Chat, Pane::TitleBar, Pane::Grid] {
        app.press("f6");
        assert_eq!(pane(&mut app), Some(expected));
    }
}

#[gpui_kit::test]
fn f6_does_nothing_in_the_full_window_chat(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    show_chat(&mut app);
    app.dispatch(actions::ToggleChatFullWindow);
    assert!(app.update(|workspace, _| workspace.chat_fills_window()));
    let before = focused(&mut app);
    app.press("f6");
    app.press("shift-f6");
    assert!(focused(&mut app) == before);
    assert!(!sidebar_is_shown(&mut app));
}

#[gpui_kit::test]
fn tab_keeps_the_focus_on_the_sidebar_and_f6_still_leaves_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.dispatch(actions::ToggleSidebar);
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::Sidebar);
    let first = focused(&mut app);
    for key in ["tab", "tab", "shift-tab", "shift-tab"] {
        app.press(key);
        assert_eq!(pane(&mut app), Some(Pane::Sidebar), "{key}");
        assert!(focused(&mut app) == first, "{key}");
    }
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::TitleBar));
}

#[gpui_kit::test]
fn tab_never_leaves_the_chat(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    show_chat(&mut app);
    for key in ["tab", "shift-tab"] {
        for _ in 0..40 {
            app.press(key);
            assert_eq!(pane(&mut app), Some(Pane::Chat), "{key}");
        }
    }
}

#[gpui_kit::test]
fn f6_from_the_palette_starts_from_the_grid_and_the_keys_do_nothing_inside_it(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    app.dispatch(actions::TogglePalette);
    assert!(the_palette_holds_the_focus(&mut app));
    app.press("f6");
    app.press("shift-f6");
    assert!(the_palette_holds_the_focus(&mut app));

    app.dispatch(actions::FocusNextPane);
    app.update_in_window(|workspace, window, cx| {
        workspace.dismiss_palette_after_command(window, cx)
    });
    assert_eq!(pane(&mut app), Some(Pane::Toolbar));

    in_grid(&mut app);
    app.dispatch(actions::TogglePalette);
    app.dispatch(actions::FocusPreviousPane);
    app.update_in_window(|workspace, window, cx| {
        workspace.dismiss_palette_after_command(window, cx)
    });
    assert_eq!(pane(&mut app), Some(Pane::TitleBar));
}

#[gpui_kit::test]
fn f6_in_a_document_that_is_not_a_workbook_goes_to_the_sidebar_and_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    close_the_workbook(&mut app);
    assert!(!sidebar_has_the_focus(&mut app));
    app.press("f6");
    assert!(sidebar_is_shown(&mut app));
    assert!(sidebar_has_the_focus(&mut app));
    app.press("f6");
    assert!(!sidebar_has_the_focus(&mut app));
}

#[gpui_kit::test]
fn f6_in_an_overlay_over_a_document_that_is_not_a_workbook_does_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    close_the_workbook(&mut app);
    app.dispatch(actions::SelectTheme);
    let before = focused(&mut app);
    app.press("f6");
    app.press("shift-f6");
    assert!(!sidebar_is_shown(&mut app));
    assert!(focused(&mut app) == before);
}

#[gpui_kit::test]
fn f6_does_nothing_while_a_toolbar_menu_is_open(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::Toolbar);
    let before: Option<FocusHandle> = focused(&mut app);
    let open_menu = app.update_app(GlobalState::register_deferred_popover);
    app.press("f6");
    app.press("shift-f6");
    assert!(focused(&mut app) == before);
    assert_eq!(pane(&mut app), Some(Pane::Toolbar));
    drop(open_menu);
    app.press("f6");
    assert_eq!(pane(&mut app), Some(Pane::FormulaBar));
}

#[gpui_kit::test]
fn enter_with_a_modifier_on_the_idle_formula_input_opens_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    app.press("ctrl-enter");
    assert!(app.update(|workspace, _| workspace.formula_bar.is_none()));
}

fn assert_rings_for_keys_only(app: &mut Harness<'_>, stop: &str) {
    assert_eq!(app.input_mode(), InputMode::Keyboard);
    assert!(app.rings_drawn() > 0, "{stop} draws no ring for a key");
    app.set_input_mode(InputMode::Pointer);
    assert_eq!(app.rings_drawn(), 0, "{stop} draws a ring for a click");
    app.set_input_mode(InputMode::Keyboard);
}

#[gpui_kit::test]
fn the_formula_input_the_add_button_and_the_chat_draw_rings_for_keys_only(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::FormulaBar);
    app.press("tab");
    assert_rings_for_keys_only(&mut app, "the formula input");

    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("tab");
    assert_rings_for_keys_only(&mut app, "the add-sheet button");

    show_chat(&mut app);
    assert_eq!(pane(&mut app), Some(Pane::Chat));
    assert_rings_for_keys_only(&mut app, "the chat composer");
}

#[gpui_kit::test]
fn the_sessions_list_of_the_chat_is_not_a_stop_and_f6_does_nothing_in_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    show_chat(&mut app);
    app.dispatch(actions::ShowChatSessions);
    assert_eq!(pane(&mut app), None);
    let before = focused(&mut app);
    app.press("f6");
    app.press("shift-f6");
    assert!(focused(&mut app) == before);

    in_grid(&mut app);
    for expected in [
        Pane::Toolbar,
        Pane::FormulaBar,
        Pane::SheetTabs,
        Pane::TitleBar,
        Pane::Grid,
    ] {
        app.press("f6");
        assert_eq!(pane(&mut app), Some(expected));
    }
}

#[gpui_kit::test]
fn f6_does_nothing_in_the_space_rename_over_a_document_that_is_not_a_workbook(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    close_the_workbook(&mut app);
    app.dispatch(actions::RenameSpace);
    assert!(app.update(|workspace, _| workspace.sidebar.renaming.is_some()));
    let before = focused(&mut app);
    app.press("f6");
    app.press("shift-f6");
    assert!(focused(&mut app) == before);
    assert!(app.update(|workspace, _| workspace.sidebar.renaming.is_some()));
}

#[gpui_kit::test]
fn escape_leaves_an_open_toolbar_menu_to_the_menu(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::Toolbar);
    let before = focused(&mut app);
    let open_menu = app.update_app(GlobalState::register_deferred_popover);
    app.press("escape");
    assert!(focused(&mut app) == before);
    assert_eq!(pane(&mut app), Some(Pane::Toolbar));
    drop(open_menu);
    app.press("escape");
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}

#[gpui_kit::test]
fn a_modifier_on_enter_or_space_does_not_press_the_add_sheet_button(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    in_grid(&mut app);
    press_f6_until(&mut app, Pane::SheetTabs);
    app.press("tab");
    let sheets = |app: &mut Harness<'_>| {
        app.update(|workspace, _| workspace.documents.active().map(|doc| doc.sheets.len()))
    };
    let before = sheets(&mut app);
    app.press("ctrl-enter");
    app.press("ctrl-space");
    assert_eq!(sheets(&mut app), before);
    app.press("enter");
    assert_eq!(sheets(&mut app), before.map(|count| count + 1));
    assert_eq!(pane(&mut app), Some(Pane::Grid));
}
