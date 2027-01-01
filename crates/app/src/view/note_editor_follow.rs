use gpui_kit::*;
use zenkai_engine::Unfollowed;
use zenkai_types::SheetId;

use super::Workspace;
use super::note_editor::{NoteTarget, Theirs};
use super::note_editor_dialog::NoteQuestion;
use crate::note_card::{NoteFollow, relocate_new_note, relocate_note};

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
        // Notes of a busy workbook read as none; this runs again when it is free.
        let Some((moves_seen, place)) = document.workbook().map(|workbook| {
            let place = document
                .shown_sheet_key()
                .zip(workbook.follower(editor.moves_seen))
                .map_or(Err(Unfollowed::Lost), |(key, follower)| {
                    follower.cell(key, editor.cell)
                });
            (workbook.moves_seen(), place)
        }) else {
            return;
        };
        let relocated = match &editor.target {
            NoteTarget::New { .. } => relocate_new_note(self.note_card.notes(), place),
            NoteTarget::Existing {
                author, original, ..
            } => relocate_note(
                self.note_card.notes(),
                place,
                author.as_deref(),
                original.as_ref(),
            ),
        };
        let (at, conflict) = match relocated {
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
        let typed = editor.input.read(cx).value().as_ref() != editor.original();
        if editor.is_new() && conflict.is_some() && !typed {
            self.note_editor = None;
            self.refocus_grid = true;
            self.sync_note_outline(cx);
            cx.notify();
            return;
        }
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
        let unchanged = editor.cell == at
            && editor.moves_seen == moves_seen
            && question.is_none()
            && editor.conflict.as_ref().map(|c| (c.at, c.text.as_ref()))
                == conflict.as_ref().map(|c| (c.at, c.text.as_ref()));
        if unchanged {
            return;
        }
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
        let dismiss = self.note_editor_read_only()
            || self
                .note_editor
                .as_ref()
                .is_some_and(|editor| editor.is_new() && editor.input.read(cx).value().is_empty());
        if dismiss {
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

    // For a workbook that leaves the screen while its note waits for an answer.
    pub(super) fn drop_note_editor(&mut self, cx: &mut Context<Self>) {
        let read_only = self.note_editor_read_only();
        let Some(editor) = self.note_editor.take() else {
            return;
        };
        let text = editor.input.read(cx).value();
        if !read_only && text.as_ref() != editor.original() {
            self.show_refused_text(text.to_string(), cx);
        }
        self.sync_note_outline(cx);
    }
}
