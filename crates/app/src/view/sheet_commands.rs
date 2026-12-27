use gpui_kit::*;
use zenkai_engine::{Engine, EngineError};
use zenkai_i18n::t;
use zenkai_types::{SheetId, SheetInfo, WorkbookId};

use super::{Severity, Workspace};
use crate::sheet_tabs;

fn sheet_named(sheets: &[SheetInfo], name: &str) -> Option<SheetId> {
    let index = sheets.iter().position(|sheet| sheet.name == name)?;
    u32::try_from(index).ok().map(SheetId)
}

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
            self.edit_on(sheet, window, cx, move |wb, sheet| wb.hide_sheet(sheet));
        }
    }

    // While the question was open another workbook can have come to the front, and an edit
    // queued before it can move the sheets, also after the answer: the name finds the sheet.
    pub(super) fn delete_confirmed_sheet(
        &mut self,
        asked: WorkbookId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.documents.get(asked).and_then(|document| {
            let at = sheet_named(&document.sheets, &name)?;
            Some((at, document.sheets.len()))
        });
        let Some((at, sheets)) = found else {
            self.notify(
                Severity::Warning,
                t!("notice.sheet_not_deleted", name = name),
                cx,
            );
            return;
        };
        if self.documents.shown_id() != Some(asked) {
            self.switch_to(asked, window, cx);
        }
        let queued = self.edit(window, cx, move |wb| {
            let now = sheet_named(&wb.sheets(), &name).ok_or(EngineError::UnknownSheet(at))?;
            wb.delete_sheet(now)
        });
        // Excel shows the sheet that takes the deleted one's place.
        let last_after = u32::try_from(sheets.saturating_sub(2)).unwrap_or(0);
        if queued && let Some(document) = self.documents.active_mut() {
            document.show_sheet_after_edit(SheetId(at.0.min(last_after)));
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

    // What was opened over a sheet list that has changed since cannot be applied, as the sheets
    // it names may have moved: it closes with no change.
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
        let paste_stale = self
            .paste_special_window_origin()
            .is_some_and(|origin| origin.sheets_changed(generation, version));
        if paste_stale {
            self.drop_paste_special_windows();
        }
        self.refocus_grid |= stale || unhide_stale || move_copy_stale || paste_stale;
    }

    // A sheet that would be the last visible one is never deleted, as in Excel.
    pub(super) fn deleting_last_visible_sheet(&self) -> bool {
        self.documents
            .active()
            .is_some_and(|document| sheet_tabs::only_visible(&document.sheets, document.sheet))
    }
}
