use gpui_kit::component::input::Input;
use gpui_kit::*;
use zenkai_agent::preferences::clean_note_author;
use zenkai_i18n::t;

use super::SettingsWindow;
use crate::agent_settings;
use crate::interface_scale::rem_px;

const FIELD_WIDTH: f32 = 240.0;

impl SettingsWindow {
    pub(super) fn note_author_control(&self) -> AnyElement {
        div()
            .w(rem_px(FIELD_WIDTH))
            .child(Input::new(&self.note_author_input).aria_label(t!("settings.row.note_author")))
            .into_any_element()
    }

    // Any setting can change while a name is being typed: the field is replaced only when the
    // stored name itself changed.
    pub(super) fn follow_note_author(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stored = agent_settings::settings(cx).general.note_author.clone();
        if stored == self.note_author_stored {
            return;
        }
        self.note_author_stored.clone_from(&stored);
        self.note_author_input
            .update(cx, |input, cx| input.set_value(stored, window, cx));
    }

    pub(super) fn commit_note_author(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.note_author_input.clone();
        let typed = input.read(cx).value().to_string();
        let name = clean_note_author(&typed);
        if name != typed {
            input.update(cx, |state, cx| state.set_value(name.clone(), window, cx));
        }
        if name != agent_settings::settings(cx).general.note_author {
            agent_settings::change(cx, move |settings| {
                settings.general.note_author = name.clone()
            });
        }
    }
}
