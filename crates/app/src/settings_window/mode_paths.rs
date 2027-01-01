use std::path::Path;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, BorrowAppContext, Modifiers, MouseButton, TestAppContext,
    VisualTestContext,
};
use zenkai_agent::preferences::ColorMode;
use zenkai_agent::settings_file::{self, SettingsPaths};

use super::rows::Section;
use super::show;
use crate::agent_settings::{self, AgentConfig};

pub(super) fn open_section(
    cx: &mut TestAppContext,
    folder: &Path,
    section: Section,
) -> (AnyWindowHandle, SettingsPaths) {
    let paths = SettingsPaths {
        folder: folder.to_path_buf(),
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(AgentConfig::default());
        cx.update_global::<AgentConfig, _>(|config, _| config.paths = Some(paths.clone()));
        cx.set_global(crate::updates::Updates::default());
        crate::keymap::init(cx);
        crate::theme::init(cx);
        crate::interface_scale::init_default(cx);
        crate::focus_ring::init(cx);
    });
    let (handle, window) = cx.update(show).expect("the settings window opens");
    cx.update(|cx| {
        handle
            .update(cx, |_, native, cx| {
                window.update(cx, |this, cx| this.select_section(section, native, cx))
            })
            .expect("the settings window is open");
    });
    cx.run_until_parked();
    (handle, paths)
}

fn mode_in_force(cx: &mut TestAppContext) -> ColorMode {
    cx.update(|cx| agent_settings::settings(cx).appearance.mode)
}

fn mode_in_file(paths: &SettingsPaths) -> ColorMode {
    settings_file::load(&paths.settings())
        .unwrap()
        .appearance
        .mode
}

fn center_of(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    card: &'static str,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    cx.run_until_parked();
    VisualTestContext::from_window(handle, cx)
        .debug_bounds(card)
        .unwrap_or_else(|| panic!("{card} is not drawn"))
        .center()
}

#[gpui_kit::test]
fn a_click_on_a_mode_card_sets_the_mode_and_writes_the_file(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (handle, paths) = open_section(cx, folder.path(), Section::Appearance);
    assert_eq!(mode_in_force(cx), ColorMode::System);
    let at = center_of(cx, handle, "color-mode-0");
    VisualTestContext::from_window(handle, cx).simulate_click(at, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(mode_in_force(cx), ColorMode::Light);
    assert_eq!(mode_in_file(&paths), ColorMode::Light);
}

#[gpui_kit::test]
fn enter_and_space_on_a_focused_mode_card_set_the_mode(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (handle, paths) = open_section(cx, folder.path(), Section::Appearance);
    for (card, key, expected) in [
        ("color-mode-1", "enter", ColorMode::Dark),
        ("color-mode-0", "space", ColorMode::Light),
    ] {
        let at = center_of(cx, handle, card);
        VisualTestContext::from_window(handle, cx).simulate_mouse_down(
            at,
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert_eq!(
            mode_in_force(cx),
            if expected == ColorMode::Dark {
                ColorMode::System
            } else {
                ColorMode::Dark
            },
            "a press alone does not choose the card"
        );
        cx.update_window(handle, |_, window, cx| window.press(key, cx))
            .expect("the settings window is open");
        cx.run_until_parked();
        assert_eq!(mode_in_force(cx), expected);
        assert_eq!(mode_in_file(&paths), expected);
    }
}
