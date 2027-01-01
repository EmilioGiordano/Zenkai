use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{CellPos, NoteEdit, SheetId, WorkbookId};

use super::note_editor::{NoteEditor, Theirs};
use super::note_editor_dialog::NoteQuestion;
use super::{Severity, Workspace};
use crate::document::{Document, EditMark};
use crate::note_card::{NoteFollow, relocate_note};

pub(super) enum NoteEditOutcome {
    Waiting,
    Done(NoteEdit),
    NoteGone,
    Failed,
}

pub(super) struct NoteEditJob {
    pub(super) document: WorkbookId,
    pub(super) sheet: SheetId,
    pub(super) at: CellPos,
    pub(super) text: String,
    pub(super) author: Option<SharedString>,
    pub(super) mark: EditMark,
    pub(super) slot: Arc<Mutex<NoteEditOutcome>>,
}

pub(super) struct PendingNoteGone {
    document: WorkbookId,
    sheet: SheetId,
    cell: CellPos,
    author: Option<SharedString>,
    text: String,
}

impl Workspace {
    pub(super) fn follow_note_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_ref().filter(|editor| !editor.gone) else {
            return;
        };
        let Some(document) = self
            .documents
            .active()
            .filter(|doc| doc.id == editor.document && doc.generation() == editor.generation)
        else {
            return;
        };
        let workbook = document.workbook();
        let moves_seen = workbook
            .as_ref()
            .map_or(editor.moves_seen, |wb| wb.moves_seen());
        let moved = workbook
            .zip(document.shown_sheet_key())
            .and_then(|(wb, key)| {
                let follower = wb.follower(editor.moves_seen)?;
                follower.place(key, editor.cell).ok()
            });
        let (at, conflict) = match relocate_note(
            self.note_card.notes(),
            editor.cell,
            moved,
            editor.author.as_deref(),
            editor.original.as_ref(),
        ) {
            NoteFollow::Gone => return self.note_editor_cell_gone(cx),
            NoteFollow::At(at) => (at, None),
            NoteFollow::ChangedMeanwhile {
                at,
                text,
                author,
                styled,
            } => (
                at,
                Some(Theirs {
                    at,
                    text: SharedString::from(text.to_string()),
                    author: author
                        .as_deref()
                        .filter(|author| !author.is_empty())
                        .map(|author| SharedString::from(author.to_string())),
                    styled,
                }),
            ),
        };
        // With nothing typed there is no text of the user to lose.
        let typed = editor.input.read(cx).value() != editor.original;
        let question = conflict
            .clone()
            .filter(|theirs| {
                typed
                    && editor
                        .conflict
                        .as_ref()
                        .is_none_or(|seen| seen.at != theirs.at || seen.text != theirs.text)
            })
            .map(NoteQuestion::ChangedMeanwhile);
        if let Some(editor) = self.note_editor.as_mut() {
            editor.cell = at;
            editor.moves_seen = moves_seen;
            editor.conflict = conflict;
        }
        if let Some(question) = question {
            self.ask_about_note(question, cx);
        }
        self.sync_note_outline(cx);
        cx.notify();
    }

    pub(super) fn note_editor_sheet_moved(&mut self, sheet: SheetId) {
        if let Some(editor) = self.note_editor.as_mut() {
            editor.sheet = sheet;
        }
    }

    pub(super) fn note_editor_cell_gone(&mut self, cx: &mut Context<Self>) {
        if self.note_editor_read_only() {
            if self.note_editor.take().is_some() {
                self.refocus_grid = true;
            }
        } else if let Some(editor) = self.note_editor.as_mut() {
            editor.gone = true;
            self.ask_about_note(NoteQuestion::CellGone, cx);
        }
        self.sync_note_outline(cx);
        cx.notify();
    }

    pub(super) fn finish_note_edits(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let has_pending = self.documents.get(id).is_some_and(Document::has_pending);
        let mut remaining = Vec::with_capacity(self.note_edits.len());
        let mut notices = Vec::new();
        for job in std::mem::take(&mut self.note_edits) {
            if job.document != id {
                remaining.push(job);
                continue;
            }
            let outcome = std::mem::replace(
                &mut *job.slot.lock().unwrap_or_else(PoisonError::into_inner),
                NoteEditOutcome::Waiting,
            );
            match outcome {
                NoteEditOutcome::Waiting => {
                    if has_pending {
                        remaining.push(job);
                    }
                }
                NoteEditOutcome::Failed => {}
                NoteEditOutcome::NoteGone => {
                    if let Some(document) = self.documents.get_mut(id)
                        && document.forget_unchanged_edit(job.mark)
                    {
                        self.retitle = true;
                    }
                    if self.documents.active_id() == Some(id) && self.note_editor.is_none() {
                        self.pending_note_gone = Some(PendingNoteGone {
                            document: id,
                            sheet: job.sheet,
                            cell: job.at,
                            author: job.author,
                            text: job.text,
                        });
                        cx.notify();
                    }
                }
                NoteEditOutcome::Done(NoteEdit::Unchanged) => {
                    if let Some(document) = self.documents.get_mut(id)
                        && document.forget_unchanged_edit(job.mark)
                    {
                        self.retitle = true;
                    }
                }
                NoteEditOutcome::Done(NoteEdit::Written) => {}
                NoteEditOutcome::Done(NoteEdit::Deleted) => {
                    notices.push(t!("note.deleted", count = 1, cell = job.at));
                }
            }
        }
        self.note_edits = remaining;
        for text in notices {
            self.notify(Severity::Info, text, cx);
        }
    }

    pub(super) fn abandon_note_edits(&mut self, id: WorkbookId) {
        self.note_edits.retain(|job| job.document != id);
    }

    pub(super) fn open_pending_note_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_note_gone.take() else {
            return;
        };
        let Some(generation) = self
            .documents
            .active()
            .filter(|doc| doc.id == pending.document)
            .map(Document::generation)
        else {
            return;
        };
        let input = self.new_note_textarea(&pending.text, window, cx);
        let subscription = cx.subscribe_in(&input, window, Self::on_note_editor_event);
        self.note_editor = Some(NoteEditor {
            document: pending.document,
            generation,
            sheet: pending.sheet,
            cell: pending.cell,
            author: pending.author,
            original: SharedString::from(pending.text),
            styled: false,
            style_confirmed: false,
            gone: true,
            conflict: None,
            moves_seen: 0,
            input,
            dialog: None,
            _subscription: subscription,
        });
        self.ask_about_note(NoteQuestion::CellGone, cx);
    }
}
