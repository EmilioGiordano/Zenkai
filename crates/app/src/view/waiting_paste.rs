use gpui_kit::*;
use zenkai_i18n::t;

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PasteCommand {
    Paste,
    Values,
    Special,
}

// A paste pressed before the copy it is meant for ended.
pub(super) struct WaitingPaste {
    command: PasteCommand,
    // Where it was pressed.
    origin: Origin,
}

impl Workspace {
    // The clipboard still holds what was there before the copy that runs, so nothing is read
    // from it until that copy ends.
    pub(super) fn paste_waits(
        &mut self,
        command: PasteCommand,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.running_copy.is_running() {
            return false;
        }
        if self.is_busy_for(command, window, cx) {
            self.notify(Severity::Info, t!("notice.still_copying"), cx);
            return true;
        }
        if self.refuse_read_only(cx) || self.refuse_several_areas(cx) {
            return true;
        }
        if let Some(document) = self.documents.sheet_on_screen() {
            let origin = Origin::of(document, self.grid.read(cx).selection());
            match &self.waiting_paste {
                None => self.waiting_paste = Some(WaitingPaste { command, origin }),
                // The same key pressed again.
                Some(first) if first.command == command && first.origin == origin => {}
                Some(_) => self.notify(Severity::Info, t!("notice.still_copying"), cx),
            }
        }
        true
    }

    fn is_busy_for(&self, command: PasteCommand, window: &Window, cx: &App) -> bool {
        // The dialog would take the keyboard from the field.
        let typing = command == PasteCommand::Special
            && (self.typing_in_a_field(cx) || self.chat_has_focus(window, cx));
        typing
            || self.prompts.blocks_input()
            || self.another_dialog_is_open()
            || self.user_is_editing(cx)
    }

    fn chat_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.chat
            .panel
            .as_ref()
            .is_some_and(|panel| panel.read(cx).has_focus(window, cx))
    }

    // The copy ended: the clipboard holds it, unless it was refused and said why.
    pub(super) fn run_waiting_paste(
        &mut self,
        copied: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !copied {
            self.waiting_paste = None;
            return;
        }
        let Some(WaitingPaste { command, origin }) = &self.waiting_paste else {
            return;
        };
        let (command, before) = (*command, origin.before);
        let in_place = self
            .documents
            .sheet_on_screen()
            .is_some_and(|document| origin.is_current(document));
        if !in_place || self.is_busy_for(command, window, cx) {
            self.drop_waiting_paste(cx);
            return;
        }
        self.waiting_paste = None;
        self.grid
            .update(cx, |grid, cx| grid.select(before.active, before.corner, cx));
        match command {
            PasteCommand::Paste => self.paste(window, cx),
            PasteCommand::Values => self.paste_values(window, cx),
            PasteCommand::Special => self.open_paste_special(window, cx),
        }
    }

    pub(super) fn drop_waiting_paste(&mut self, cx: &mut Context<Self>) {
        if self.waiting_paste.take().is_some() {
            self.notify(Severity::Info, t!("notice.paste_cancelled"), cx);
        }
    }

    pub(super) fn with_waiting_paste_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        // Before the grid, which keeps Esc for itself while it draws the frames of a copy.
        root.capture_action(cx.listener(|this, _: &zenkai_grid::Cancel, _, cx| {
            if this.waiting_paste.take().is_some() {
                cx.stop_propagation();
            }
        }))
        // A text field reads the clipboard by itself.
        .capture_action(cx.listener(
            |this, _: &gpui_kit::component::input::Paste, _, cx| {
                if this.running_copy.is_running() {
                    this.notify(Severity::Info, t!("notice.still_copying"), cx);
                    cx.stop_propagation();
                }
            },
        ))
    }
}
