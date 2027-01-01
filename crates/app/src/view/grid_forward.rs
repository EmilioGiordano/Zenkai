use gpui_kit::*;
use zenkai_grid::Grid;

use super::{Workspace, goal_seek::Session};

impl Workspace {
    // The palette is not under the grid, so its commands are not the grid's to refuse: they
    // run only where the same key would reach the grid.
    pub(super) fn forward_to_grid(
        &mut self,
        cx: &mut Context<Self>,
        command: impl FnOnce(&mut Grid, &mut Context<Grid>),
    ) -> bool {
        if !self.grid_takes_commands() {
            return false;
        }
        self.grid.update(cx, command);
        true
    }

    fn grid_takes_commands(&self) -> bool {
        self.documents.sheet_on_screen().is_some()
            && !self.chat_fills_window()
            && !self.prompts.blocks_input()
            && self.formula_bar.is_none()
            && self.note_editor.is_none()
            && self.paste_special.is_none()
            && !self.another_dialog_is_open()
            && self.close_dialog.is_none()
            && self.csv_preview.is_none()
            && self.space_panel.is_none()
            && self.theme_picker.is_none()
            && self.filter_list.is_none()
            && self.error_menu.is_none()
            && matches!(self.goal_seek, Session::Idle)
    }
}
