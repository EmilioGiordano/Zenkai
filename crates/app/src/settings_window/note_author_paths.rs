use gpui_kit::{AnyWindowHandle, Focusable as _, TestAppContext, VisualTestContext};
use zenkai_agent::settings_file::{self, SettingsPaths};

use super::mode_paths::open_section;
use super::rows::Section;
use super::{SettingsWindow, show};
use crate::agent_settings;

fn window_of(cx: &mut TestAppContext) -> gpui_kit::Entity<SettingsWindow> {
    cx.update(show).expect("the settings window is open").1
}

fn name_in_force(cx: &mut TestAppContext) -> String {
    cx.update(|cx| agent_settings::settings(cx).general.note_author.clone())
}

fn name_in_file(paths: &SettingsPaths) -> String {
    settings_file::load(&paths.settings())
        .unwrap()
        .general
        .note_author
}

fn field_text(cx: &mut TestAppContext) -> String {
    let window = window_of(cx);
    cx.update(|cx| {
        window
            .read(cx)
            .note_author_input
            .read(cx)
            .value()
            .to_string()
    })
}

fn commit(cx: &mut TestAppContext, handle: AnyWindowHandle, typed: &'static str) {
    let window = window_of(cx);
    cx.update(|cx| {
        handle
            .update(cx, |_, native, cx| {
                window.update(cx, |this, cx| {
                    this.note_author_input
                        .update(cx, |field, cx| field.set_value(typed, native, cx));
                    this.commit_note_author(native, cx);
                })
            })
            .expect("the settings window is open");
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_committed_name_is_cleaned_stored_and_written_to_the_file(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (handle, paths) = open_section(cx, folder.path(), Section::General);
    assert_eq!(name_in_force(cx), "");
    commit(cx, handle, "  Ana López  ");
    assert_eq!(name_in_force(cx), "Ana López");
    assert_eq!(name_in_file(&paths), "Ana López");
    assert_eq!(field_text(cx), "Ana López");
}

#[gpui_kit::test]
fn the_field_shows_the_stored_name_and_follows_a_reset(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (_, paths) = open_section(cx, folder.path(), Section::General);
    cx.update(|cx| {
        agent_settings::change(cx, |settings| {
            settings.general.note_author = "Ana".to_string()
        })
    });
    cx.run_until_parked();
    assert_eq!(field_text(cx), "Ana");
    assert_eq!(name_in_file(&paths), "Ana");

    cx.update(|cx| {
        agent_settings::change(cx, |settings| {
            super::rows::RowId::NoteAuthor.reset_settings(settings)
        })
    });
    cx.run_until_parked();
    assert_eq!(field_text(cx), "");
    assert_eq!(name_in_file(&paths), "");
}

#[gpui_kit::test]
fn a_name_being_typed_survives_other_settings_and_is_stored_on_leaving_the_field(
    cx: &mut TestAppContext,
) {
    let folder = tempfile::tempdir().unwrap();
    let (handle, paths) = open_section(cx, folder.path(), Section::General);
    let window = window_of(cx);
    cx.update(|cx| {
        handle
            .update(cx, |_, native, cx| {
                let field = window.read(cx).note_author_input.focus_handle(cx);
                native.focus(&field, cx);
            })
            .expect("the settings window is open");
    });
    VisualTestContext::from_window(handle, cx).simulate_input("Ana");
    cx.update(|cx| agent_settings::change(cx, |settings| settings.general.sign_notes = true));
    cx.run_until_parked();
    assert_eq!(field_text(cx), "Ana");
    assert_eq!(name_in_force(cx), "");

    VisualTestContext::from_window(handle, cx).simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(name_in_force(cx), "Ana");
    assert_eq!(name_in_file(&paths), "Ana");
    assert_eq!(field_text(cx), "Ana");
}
