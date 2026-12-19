use gpui_kit::*;
use zenkai_engine::Engine;
use zenkai_types::WorkbookId;

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::dedupe::{Chosen, Outcome, Settled, Slot, engine_refusal, settle, stale_text};
use crate::document::{Document, EditMark};
use crate::job_pill::LongJob;

// A removal that was queued and has not ended. `mark` is the document as it was before, for a
// removal that finds nothing.
pub(super) struct Removal {
    document: WorkbookId,
    slot: Slot,
    mark: EditMark,
}

impl Workspace {
    pub(super) fn start_removal(
        &mut self,
        origin: Origin,
        chosen: Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((current, mark)) = self
            .documents
            .active()
            .map(|document| (origin.is_current(document), document.edit_mark()))
        else {
            return;
        };
        if !current {
            self.notify(Severity::Warning, stale_text(), cx);
            return;
        }
        let Chosen {
            range,
            headers,
            columns,
        } = chosen;
        let sheet = origin.sheet;
        let slot = Slot::new();
        let left_by_edit = slot.clone();
        self.forget_review_range(sheet, range, cx);
        let queued = self.edit(window, cx, move |workbook| {
            match workbook.remove_duplicate_rows(sheet, range, headers, &columns) {
                Ok(rows) => {
                    left_by_edit.fill(Outcome::Done(rows));
                    Ok(())
                }
                // Worded by this command, so the generic edit failure notice stays out.
                Err(error) => match engine_refusal(&error) {
                    Some(refusal) => {
                        left_by_edit.fill(Outcome::Refused(refusal));
                        Ok(())
                    }
                    None => {
                        left_by_edit.fill(Outcome::Failed);
                        Err(error)
                    }
                },
            }
        });
        if !queued {
            return;
        }
        self.removal = Some(Removal {
            document: origin.document,
            slot,
            mark,
        });
        self.start_long_job(LongJob::RemovingDuplicates, cx);
    }

    // While a removal runs the grid takes no edits and drops keystrokes, so none is replayed
    // when it ends.
    pub(super) fn editing_blocked(&self) -> bool {
        self.removal
            .as_ref()
            .is_some_and(|removal| Some(removal.document) == self.documents.active_id())
            || self
                .conversion
                .as_ref()
                .is_some_and(|conversion| Some(conversion.document) == self.documents.active_id())
            || self.goal_seek_is_solving()
            || self.goal_seek_previews_active()
            || self.paste_special_blocks_editing()
            || self.condfmt_blocks_editing()
            || self.text_columns_is_running()
            || self
                .text_splitting
                .as_ref()
                .is_some_and(|splitting| Some(splitting.document) == self.documents.active_id())
            || self.rotation_is_running()
            || self.fill_series_blocks_editing()
            || self
                .find_bar()
                .is_some_and(|bar| matches!(bar.job, crate::find::Job::Replacing(..)))
    }

    // Called when a batch of `id` ends: the removal reports once its own batch has.
    pub(super) fn finish_removal(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(removal) = self
            .removal
            .as_ref()
            .filter(|removal| removal.document == id)
        else {
            return;
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let settled = settle(removal.slot.read(), queued);
        if settled == Settled::Pending {
            return;
        }
        let Some(removal) = self.removal.take() else {
            return;
        };
        self.end_long_job(LongJob::RemovingDuplicates, cx);
        if settled.wrote_nothing()
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(removal.mark)
        {
            self.retitle = true;
        }
        match settled {
            Settled::Reported(report) => self.notify(Severity::Info, report.text(), cx),
            Settled::Refused(refusal) => self.refuse_duplicates(refusal, cx),
            Settled::Pending | Settled::Silent => {}
        }
    }

    // The document the removal ran in is gone, or a newer one took its place.
    pub(super) fn abandon_removal(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .removal
            .as_ref()
            .is_some_and(|removal| removal.document == id)
        {
            self.removal = None;
            self.end_long_job(LongJob::RemovingDuplicates, cx);
        }
    }
}
