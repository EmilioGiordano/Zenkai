use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::{App, Context, Window};
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{NotesDeleted, SheetId, WorkbookId, selects_deletable_note};

use super::{Severity, Workspace};
use crate::document::{Document, EditMark};

enum DeleteOutcome {
    Waiting,
    Done(NotesDeleted),
    Failed,
}

pub(super) struct DeleteNotesJob {
    document: WorkbookId,
    mark: EditMark,
    slot: Arc<Mutex<DeleteOutcome>>,
}

fn delete_notice(outcome: &NotesDeleted) -> String {
    let deleted = outcome
        .deleted
        .first()
        .map(|cell| t!("note.deleted", count = outcome.deleted.len(), cell = cell));
    let kept =
        (outcome.threads_kept > 0).then(|| t!("note.threads_kept", count = outcome.threads_kept));
    match (deleted, kept) {
        (Some(deleted), Some(kept)) => format!("{deleted}. {kept}"),
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => t!("note.none_here").to_string(),
    }
}

impl Workspace {
    pub(super) fn selection_has_deletable_note(&self, cx: &App) -> bool {
        let grid = self.grid.read(cx);
        let areas = grid.selected_areas();
        selects_deletable_note(self.note_card.notes(), &areas, grid.merges())
    }

    pub(super) fn delete_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let areas = self.selected_areas(cx);
        self.delete_notes_with(sheet, window, cx, move |wb, sheet| {
            wb.delete_notes(sheet, &areas)
        });
    }

    // Runs a deletion of notes and tells its result once it ends. False when it cannot run now.
    pub(super) fn delete_notes_with(
        &mut self,
        sheet: SheetId,
        window: &mut Window,
        cx: &mut Context<Self>,
        delete: impl FnOnce(&mut Workbook, SheetId) -> Result<NotesDeleted, EngineError>
        + Send
        + 'static,
    ) -> bool {
        let Some((document, mark)) = self
            .documents
            .active()
            .map(|document| (document.id, document.edit_mark()))
        else {
            return false;
        };
        let slot = Arc::new(Mutex::new(DeleteOutcome::Waiting));
        let filler = Arc::clone(&slot);
        let queued = self.edit_on(sheet, window, cx, move |wb, sheet| {
            let deleted = delete(wb, sheet);
            let (outcome, result) = match deleted {
                Ok(deleted) => (DeleteOutcome::Done(deleted), Ok(())),
                Err(error) => (DeleteOutcome::Failed, Err(error)),
            };
            *filler.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
            result
        });
        if queued {
            self.note_deletes.push(DeleteNotesJob {
                document,
                mark,
                slot,
            });
        }
        queued
    }

    pub(super) fn finish_note_deletes(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let has_pending = self.documents.get(id).is_some_and(Document::has_pending);
        let mut remaining = Vec::with_capacity(self.note_deletes.len());
        let mut notices = Vec::new();
        for job in std::mem::take(&mut self.note_deletes) {
            if job.document != id {
                remaining.push(job);
                continue;
            }
            let outcome = std::mem::replace(
                &mut *job.slot.lock().unwrap_or_else(PoisonError::into_inner),
                DeleteOutcome::Waiting,
            );
            match outcome {
                DeleteOutcome::Waiting => {
                    if has_pending {
                        remaining.push(job);
                    }
                }
                DeleteOutcome::Failed => {}
                DeleteOutcome::Done(deleted) => {
                    if deleted.deleted.is_empty()
                        && let Some(document) = self.documents.get_mut(id)
                        && document.forget_unchanged_edit(job.mark)
                    {
                        self.retitle = true;
                    }
                    notices.push(delete_notice(&deleted));
                }
            }
        }
        self.note_deletes = remaining;
        for text in notices {
            self.notify(Severity::Info, text, cx);
        }
    }

    pub(super) fn abandon_note_deletes(&mut self, id: WorkbookId) {
        self.note_deletes.retain(|job| job.document != id);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use zenkai_i18n::t;
    use zenkai_types::{CellNote, CellPos, NoteKind, NotesDeleted, Range};

    use super::{delete_notice, selects_deletable_note};

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn note(a1: &str, kind: NoteKind) -> CellNote {
        CellNote {
            at: at(a1),
            author: None,
            text: Arc::from("text"),
            kind,
            styled: false,
            thread: Arc::default(),
        }
    }

    #[test]
    fn selection_menu_only_shows_delete_for_deletable_notes_including_merged_cells() {
        let notes = [
            note("B2", NoteKind::Note),
            note("C2", NoteKind::Threaded),
            note("G2", NoteKind::Note),
        ];
        let merges = [range("F1:G2")];
        assert!(selects_deletable_note(&notes, &[range("B2")], &merges));
        assert!(!selects_deletable_note(&notes, &[range("C2")], &merges));
        assert!(!selects_deletable_note(&notes, &[range("A1")], &merges));
        assert!(selects_deletable_note(&notes, &[range("F1")], &merges));
        assert!(selects_deletable_note(
            &notes,
            &[range("A1"), range("F1")],
            &merges
        ));
    }

    #[test]
    fn delete_notice_covers_single_multiple_threads_and_empty_selections() {
        assert_eq!(
            delete_notice(&NotesDeleted::default()),
            t!("note.none_here")
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: vec![at("B2")],
                threads_kept: 0,
            }),
            t!("note.deleted", count = 1, cell = at("B2"))
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: vec![at("B2"), at("C3")],
                threads_kept: 0,
            }),
            t!("note.deleted", count = 2)
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: vec![at("B2")],
                threads_kept: 1,
            }),
            format!(
                "{}. {}",
                t!("note.deleted", count = 1, cell = at("B2")),
                t!("note.threads_kept", count = 1)
            )
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: Vec::new(),
                threads_kept: 2,
            }),
            t!("note.threads_kept", count = 2)
        );
    }
}
