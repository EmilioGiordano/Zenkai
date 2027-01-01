use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::{App, Context, Window};
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::{CellNote, NoteKind, NotesDeleted, Range, WorkbookId};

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

fn has_deletable_note(notes: &[CellNote], areas: &[Range], merges: &[Range]) -> bool {
    notes.iter().any(|note| {
        if note.kind != NoteKind::Note {
            return false;
        }
        match merges.iter().find(|merge| merge.contains(note.at)) {
            Some(merge) => areas.iter().any(|area| area.intersects(merge)),
            None => areas.iter().any(|area| area.contains(note.at)),
        }
    })
}

fn threads_kept_notice(count: usize) -> String {
    if count == 1 {
        t!("note.threads_kept.one").to_string()
    } else {
        t!("note.threads_kept.other", count = count)
    }
}

fn delete_notice(outcome: &NotesDeleted) -> String {
    let deleted = match outcome.deleted.as_slice() {
        [] => None,
        [cell] => Some(t!("note.deleted.one", cell = cell)),
        cells => Some(t!("note.deleted.other", count = cells.len())),
    };
    match (deleted, outcome.threads_kept) {
        (Some(deleted), 0) => deleted,
        (Some(deleted), kept) => format!("{deleted}. {}", threads_kept_notice(kept)),
        (None, 0) => t!("note.none_here").to_string(),
        (None, kept) => threads_kept_notice(kept),
    }
}

impl Workspace {
    pub(super) fn selection_has_deletable_note(&self, cx: &App) -> bool {
        let grid = self.grid.read(cx);
        let areas = grid.selected_areas();
        has_deletable_note(self.note_card.notes(), &areas, grid.merges())
    }

    pub(super) fn delete_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((document, sheet, mark)) = self
            .documents
            .active()
            .map(|document| (document.id, document.sheet, document.edit_mark()))
        else {
            return;
        };
        let areas = self.selected_areas(cx);
        let slot = Arc::new(Mutex::new(DeleteOutcome::Waiting));
        let filler = Arc::clone(&slot);
        let queued = self.edit_on(sheet, window, cx, move |wb, sheet| {
            match wb.delete_notes(sheet, &areas) {
                Ok(outcome) => {
                    *filler.lock().unwrap_or_else(PoisonError::into_inner) =
                        DeleteOutcome::Done(outcome);
                    Ok(())
                }
                Err(error) => {
                    *filler.lock().unwrap_or_else(PoisonError::into_inner) = DeleteOutcome::Failed;
                    Err(error)
                }
            }
        });
        if queued {
            self.note_deletes.push(DeleteNotesJob {
                document,
                mark,
                slot,
            });
        }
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

    use super::{delete_notice, has_deletable_note};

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
        assert!(has_deletable_note(&notes, &[range("B2")], &merges));
        assert!(!has_deletable_note(&notes, &[range("C2")], &merges));
        assert!(!has_deletable_note(&notes, &[range("A1")], &merges));
        assert!(has_deletable_note(&notes, &[range("F1")], &merges));
        assert!(has_deletable_note(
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
            t!("note.deleted.one", cell = at("B2"))
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: vec![at("B2"), at("C3")],
                threads_kept: 0,
            }),
            t!("note.deleted.other", count = 2)
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: vec![at("B2")],
                threads_kept: 1,
            }),
            format!(
                "{}. {}",
                t!("note.deleted.one", cell = at("B2")),
                t!("note.threads_kept.one")
            )
        );
        assert_eq!(
            delete_notice(&NotesDeleted {
                deleted: Vec::new(),
                threads_kept: 2,
            }),
            t!("note.threads_kept.other", count = 2)
        );
    }
}
