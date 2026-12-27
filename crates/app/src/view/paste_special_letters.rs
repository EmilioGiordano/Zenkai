use gpui_kit::*;
use zenkai_engine::Operation;
use zenkai_i18n::t;

use super::Workspace;
use crate::internal_clip::special::Content;

#[derive(Clone, Copy)]
enum Control {
    Paste(Content),
    Operation(Operation),
    SkipBlanks,
    Transpose,
}

// In the order of the letters of `paste_special.letters`, where a dash is a control without one.
const CONTROLS: [Control; 11] = [
    Control::Paste(Content::All),
    Control::Paste(Content::Formulas),
    Control::Paste(Content::Values),
    Control::Paste(Content::Formats),
    Control::Operation(Operation::None),
    Control::Operation(Operation::Add),
    Control::Operation(Operation::Subtract),
    Control::Operation(Operation::Multiply),
    Control::Operation(Operation::Divide),
    Control::SkipBlanks,
    Control::Transpose,
];

fn control_of(key: &str, letters: &str) -> Option<Control> {
    let is_letter = key.chars().all(char::is_alphabetic);
    letters
        .split_whitespace()
        .zip(CONTROLS)
        .find(|(letter, _)| is_letter && letter.eq_ignore_ascii_case(key))
        .map(|(_, control)| control)
}

impl Workspace {
    // The letters Excel underlines in this dialog. With Alt they are shortcuts of the workspace, and
    // the V still held from Ctrl+Alt+V is no choice.
    pub(super) fn press_paste_special_letter(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = event.keystroke.modifiers;
        if event.is_held || held.alt || held.control || held.platform || held.function {
            return;
        }
        let Some(state) = self.paste_special.as_ref().map(|dialog| dialog.state) else {
            return;
        };
        let Some(control) = control_of(&event.keystroke.key, t!("paste_special.letters")) else {
            return;
        };
        cx.stop_propagation();
        match control {
            Control::Paste(content) if state.offers(content) => {
                self.pick_paste_special(content, window, cx)
            }
            Control::Operation(operation) if state.offers_operations() => {
                self.pick_paste_special_operation(operation, window, cx)
            }
            Control::SkipBlanks if !state.is_cut() => {
                self.click_paste_special_skip_blanks(window, cx)
            }
            Control::Transpose if !state.is_cut() => self.click_paste_special_transpose(window, cx),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_i18n::embedded_catalog;
    use zenkai_types::Language;

    use super::{CONTROLS, control_of};

    #[test]
    fn no_letter_names_two_controls_in_any_language() {
        for language in [Language::English, Language::Spanish] {
            let catalog = embedded_catalog(language).unwrap();
            let letters = catalog.get("paste_special.letters").unwrap();
            let mut known: Vec<&str> = letters.split_whitespace().collect();
            assert_eq!(known.len(), CONTROLS.len(), "{letters}");
            known.retain(|letter| *letter != "-");
            let count = known.len();
            known.sort_unstable();
            known.dedup();
            assert_eq!(known.len(), count, "{letters}");
        }
        assert!(control_of("-", "- V").is_none());
        assert!(control_of("v", "- V").is_some());
    }
}
