use gpui_kit::*;
use zenkai_engine::{Engine, EngineError};
use zenkai_i18n::t;
use zenkai_types::{SheetId, WorkbookId};

use super::{Severity, Workspace};
use crate::sheet_tabs;

impl Workspace {
    // The sheet it hides is the active one; the sheet that takes its place is settled once
    // the edit has run, from the workbook as it is then.
    pub(super) fn hide_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheet = document.sheet;
        if !sheet_tabs::can_hide(&document.sheets, sheet) {
            self.notify(Severity::Warning, t!("notice.last_visible_sheet"), cx);
            return;
        }
        if self.enter_typed_text(window, cx) {
            self.edit(window, cx, move |wb| wb.hide_sheet(sheet));
        }
    }

    // While the question was open another workbook can have come to the front, and an edit
    // queued before it can have moved the sheets, so the sheet is looked up by its name.
    pub(super) fn delete_confirmed_sheet(
        &mut self,
        asked: WorkbookId,
        sheet: SheetId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_to(asked, window, cx);
        let Some(document) = self.documents.active().filter(|open| open.id == asked) else {
            return;
        };
        let last_after = u32::try_from(document.sheets.len().saturating_sub(2)).unwrap_or(0);
        let queued = self.edit(window, cx, move |wb| {
            let named = wb.sheets().iter().position(|info| info.name == name);
            let found = named
                .and_then(|index| u32::try_from(index).ok())
                .ok_or(EngineError::UnknownSheet(sheet))?;
            wb.delete_sheet(SheetId(found))
        });
        // Excel shows the sheet that takes the deleted one's place.
        if queued && let Some(document) = self.documents.active_mut() {
            document.show_sheet_after_edit(SheetId(sheet.0.min(last_after)));
        }
    }

    // Ctrl+PageDown and Ctrl+PageUp step through the tab strip, past the hidden sheets.
    pub(super) fn step_sheet(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let from_strip = self.panes.sheet_tabs.is_focused(window);
        if let Some(next) = sheet_tabs::neighbour(document.strip_ids(), document.sheet, forward) {
            self.switch_sheet(next, window, cx);
            self.settle_tab_strip(from_strip, window, cx);
        }
    }

    // For a sheet an agent, a chat reference or a search names: a hidden one cannot be shown
    // without unhiding it, and the caller must not go on to select cells on another sheet.
    pub(super) fn show_sheet(
        &mut self,
        sheet: SheetId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(document) = self.documents.active() else {
            return false;
        };
        if sheet == document.sheet {
            return true;
        }
        if !document.is_shown(sheet) {
            if let Some(notice) = sheet_tabs::sheet_hidden_notice(&document.sheets, sheet) {
                self.notify(Severity::Info, notice, cx);
            }
            return false;
        }
        self.switch_sheet(sheet, window, cx);
        self.active_sheet() == Some(sheet)
    }

    // What the Tab color card and the Unhide dialog chose from a sheet list that has changed
    // since cannot be applied, as the sheets they name may have moved: they close with no change.
    pub(super) fn close_sheet_dialogs_gone_stale(&mut self, generation: u64, version: u64) {
        let stale = self
            .tab_color
            .as_ref()
            .is_some_and(|card| card.generation == generation && card.sheets_version != version);
        let unhide_stale = self.unhide.as_ref().is_some_and(|dialog| {
            dialog.generation == generation && dialog.sheets_version != version
        });
        let move_copy_stale = self.move_copy.as_ref().is_some_and(|dialog| {
            dialog.generation == generation && dialog.sheets_version != version
        });
        if stale {
            self.tab_color = None;
        }
        if unhide_stale {
            self.unhide = None;
        }
        if move_copy_stale {
            self.move_copy = None;
        }
        self.refocus_grid |= stale || unhide_stale || move_copy_stale;
    }

    // A sheet that would be the last visible one is never deleted, as in Excel.
    pub(super) fn deleting_last_visible_sheet(&self) -> bool {
        self.documents
            .active()
            .is_some_and(|document| sheet_tabs::only_visible(&document.sheets, document.sheet))
    }
}
