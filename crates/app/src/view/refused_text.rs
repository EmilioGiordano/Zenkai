use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::{App, Context, Focusable as _, Window};
use zenkai_engine::{EngineError, Workbook};
use zenkai_grid::{EditMode, Entry, EntryCheck};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::areas::{Budget, within_budget};
use super::{Lifetime, Severity, Workspace};

// The typed texts an edit batch refused, for the interface to show once it ends.
#[derive(Clone, Default)]
pub(super) struct RefusedTexts(Arc<Mutex<Vec<String>>>);

impl RefusedTexts {
    // Runs an edit that enters `text`, and keeps it when the engine refuses it.
    pub(super) fn keep_if_refused<T>(
        &self,
        text: &str,
        workbook: &mut Workbook,
        enter: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        enter(workbook).inspect_err(|_| self.lock().push(text.to_string()))
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Workspace {
    // Opens the editor again with a text the engine would refuse, as Excel leaves it open. True
    // when it did, and then the caller writes nothing.
    pub(super) fn give_back_refused(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(error) = self.known_refusal(sheet, pos, text, None) else {
            return false;
        };
        self.notify_edit_error(&error, cx);
        self.grid.update(cx, |grid, cx| {
            if grid.selection().active != pos {
                grid.select(pos, pos, cx);
            }
            grid.begin_edit(pos, text.to_string(), text.len(), EditMode::Edit, cx);
        });
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        true
    }

    // Leaves the editor of the grid open while its text cannot be entered.
    pub(super) fn check_entries(&self, cx: &mut Context<Self>) {
        let workspace = cx.weak_entity();
        let check: EntryCheck = Rc::new(move |entry, cx| {
            workspace.upgrade().is_none_or(|workspace| {
                let workspace = workspace.read(cx);
                workspace.refusal_of(entry).is_none()
            })
        });
        self.grid.update(cx, |grid, _| grid.set_entry_check(check));
    }

    pub(super) fn refusal_of(&self, entry: &Entry) -> Option<EngineError> {
        let sheet = self.active_sheet()?;
        self.known_refusal(sheet, entry.pos, &entry.text, entry.filled.as_deref())
    }

    // For the menu of the grid, which is built once the click has ended the edit it could end. The
    // formula bar ends its own a frame later.
    pub(super) fn keeps_refused_text(&self, cx: &App) -> bool {
        self.grid.read(cx).editor().is_some()
            || self.note_editor.is_some()
            || self.formula_bar.as_ref().is_some_and(|bar| {
                let text = bar.input.read(cx).value();
                text != bar.original
                    && self
                        .known_refusal(bar.sheet, bar.pos, &text, None)
                        .is_some()
            })
    }

    // Edits that wait may change the answer, so while there are any the batch tells instead.
    fn known_refusal(
        &self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        filled: Option<&[Range]>,
    ) -> Option<EngineError> {
        if !self.can_enter_text() || self.active_sheet() != Some(sheet) {
            return None;
        }
        let document = self.documents.active()?;
        if document.has_pending() {
            return None;
        }
        let workbook = document.workbook()?;
        match filled {
            None => workbook.typed_refusal(sheet, pos, text),
            Some(ranges) => within_budget(ranges, Budget::Filled)
                .err()
                .or_else(|| workbook.fill_refusal(sheet, text, ranges)),
        }
    }

    // For a refused text with no editor to go back to.
    pub(super) fn show_refused_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.post(
            Severity::Error,
            t!("notice.typed_text_refused").into(),
            Some(text.into()),
            Lifetime::UntilReplaced,
        );
        cx.notify();
    }

    pub(super) fn show_texts_refused_by_the_batch(&mut self, cx: &mut Context<Self>) {
        for text in self.refused_texts.take() {
            self.show_refused_text(text, cx);
        }
    }
}
