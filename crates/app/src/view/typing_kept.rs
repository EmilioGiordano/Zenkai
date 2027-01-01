use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};
use crate::document::Document;

// Where a text being typed is once the sheets changed under it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Typing {
    Off,
    OnItsSheet,
    SheetGone,
}

impl Typing {
    // `sheet` is the key of the sheet typed on, read before the change reached the document.
    pub(super) fn after_change(sheet: Option<u32>, document: &mut Document) -> Typing {
        match sheet {
            None => Typing::Off,
            Some(key) if document.stay_on_sheet(key) => Typing::OnItsSheet,
            Some(_) => Typing::SheetGone,
        }
    }
}

impl Workspace {
    pub(super) fn sheet_typed_on(&self, id: WorkbookId, cx: &App) -> Option<u32> {
        if self.documents.active_id() != Some(id) || !self.user_is_editing(cx) {
            return None;
        }
        self.documents.get(id)?.shown_sheet_key()
    }

    // The grid after the sheets changed: resetting it would drop the text being typed.
    pub(super) fn show_changed_sheets(&mut self, typing: Typing, cx: &mut Context<Self>) {
        match typing {
            Typing::Off => self.load_sheet_view(cx),
            Typing::OnItsSheet => self.keep_typing_on_its_sheet(cx),
            Typing::SheetGone => {
                self.drop_typed_text(cx);
                self.load_sheet_view(cx);
            }
        }
    }

    fn keep_typing_on_its_sheet(&mut self, cx: &mut Context<Self>) {
        if let Some(sheet) = self.active_sheet() {
            if let Some(bar) = &mut self.formula_bar {
                bar.sheet = sheet;
            }
            self.note_editor_sheet_moved(sheet);
        }
        let view = self.shown_sheet_view(cx);
        self.grid.update(cx, |grid, cx| grid.update_view(view, cx));
        self.sync_active_note_description(cx);
        self.sync_format_painter_grid(cx);
        self.sync_pending_highlight(cx);
        self.sync_review_marks(cx);
        self.refresh_cells(cx);
    }

    // The formula bar would enter its text in the sheet that took the place of its own.
    fn drop_typed_text(&mut self, cx: &mut Context<Self>) {
        self.note_editor_cell_gone(cx);
        let in_cell = self.grid.update(cx, |grid, cx| grid.take_edit(cx));
        let bar = self.formula_bar.take();
        self.refocus_grid |= bar.is_some();
        let in_bar = bar.is_some_and(|bar| bar.input.read(cx).value() != bar.original);
        if in_cell.is_some() || in_bar {
            self.notify(Severity::Warning, t!("notice.typed_sheet_gone"), cx);
        }
    }
}
