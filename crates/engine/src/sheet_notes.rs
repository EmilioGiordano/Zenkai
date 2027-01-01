// A sheet's notes: its comments part, the threaded comments beside it and the VML shapes
// that show them. A row or column move takes them to the cells they moved to, as Excel does,
// and the next save into the file writes the three parts again. They are kept only when
// every part reads back with certainty; otherwise the sheet has none here, a row or column
// move drops its relationships and reports the loss, and a sort is refused (`sheet_elements`).
//
// The three are written as read, with each ref, shape and box moved and the notes of deleted
// cells cut out.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use ironcalc::export::escape_xml;
use roxmltree::{Document, Node};
use zenkai_types::{
    CellNote, CellPos, ColIdx, LineAxis, LineChange, LineOp, NoteEdit, NoteKind, NotesDeleted,
    RowIdx, ThreadComment, selected_notes,
};
use zenkai_xlsx_reader::{BesideNotes, NotePart, NoteParts, decoded_xlsx_chars};

use crate::error::EngineError;
use crate::kept_beside::Weight;
use crate::new_notes::{
    CreatedNote, ShapeBlocks, blocks_of, empty_comments_text, empty_vml_text, normalize_new_note,
    splice_added_comments, splice_added_shapes, vml_has_relationships, with_shape_block,
};
use crate::note_drawing::{Replaced, is, only_child, shapes};
use crate::row_moves::RowMoves;
use crate::save::rejected;

pub(crate) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const THREADED: &str = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";
// Excel's limit for the text of one note.
pub(crate) const MAX_NOTE_CHARS: usize = 32_767;
// Excel counts its 32,767-unit limit in UTF-16 code units, author line included.
pub(crate) const MAX_NOTE_UTF16: usize = 32_767;
pub(crate) const MAX_AUTHOR_CHARS: usize = 255;

pub(crate) fn empty_notes() -> Arc<[CellNote]> {
    static EMPTY: OnceLock<Arc<[CellNote]>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(Arc::default))
}

pub(crate) fn empty_thread() -> Arc<[ThreadComment]> {
    static EMPTY: OnceLock<Arc<[ThreadComment]>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(Arc::default))
}

fn empty_text() -> Arc<str> {
    static EMPTY: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::from("")))
}

fn shown_texts(shown: &[CellNote]) -> impl Iterator<Item = &Arc<str>> {
    shown.iter().flat_map(|note| {
        std::iter::once(&note.text).chain(&note.author).chain(
            note.thread
                .iter()
                .flat_map(|comment| std::iter::once(&comment.text).chain(&comment.author)),
        )
    })
}

pub(crate) fn still_held_shown(shown: &Arc<[CellNote]>, weight: &mut Weight) {
    weight.still_held_shared(shown);
    for note in shown.iter() {
        weight.still_held_shared(&note.thread);
    }
    weight.still_held(shown_texts(shown));
}

pub(crate) fn weigh_shown(shown: &Arc<[CellNote]>, weight: &mut Weight) {
    weight.shared(shown, |weight| {
        weight.allocation(shown.len() * size_of::<CellNote>());
        for note in shown.iter() {
            weight.shared(&note.thread, |weight| {
                weight.allocation(note.thread.len() * size_of::<ThreadComment>());
            });
        }
        weight.texts(shown_texts(shown));
    });
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum NoteSource {
    // Where the comments part read with the workbook puts it.
    Read(CellPos),
    Created { author: Option<Arc<str>> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NotesStorage {
    InFile,
    New,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum DrawingLinks {
    SelfContained,
    HasRelationships,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Note {
    source: NoteSource,
    // None once a deleted row or column took its cell.
    at: Option<CellPos>,
    rewritten: Option<Arc<str>>,
    // UTF-16 code units of the raw author line (`author:\n`) when present, else 0.
    author_utf16: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    name: Arc<str>,
    text: Arc<str>,
}

impl Part {
    fn of(part: &NotePart) -> Part {
        Part {
            name: part.name.as_str().into(),
            text: part.text.as_str().into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notes {
    comments: Part,
    threaded: Option<Part>,
    drawing: Part,
    // Of the sheet's relationships to the three parts.
    rel_ids: Vec<String>,
    // In the relationships of the sheet or in the drawing.
    pub(crate) beside: BesideNotes,
    has_controls: bool,
    storage: NotesStorage,
    drawing_links: DrawingLinks,
    // Read notes in the order of the comments part, followed by created notes.
    notes: Vec<Note>,
    // Live notes sorted by row then column, for display.
    shown: Arc<[CellNote]>,
    // Of the parts' text, taken once when read.
    digest: u64,
}

// Every save hashes a sheet's notes into its print; the parts' text is hashed once when
// read, and its digest stands for it.
impl Hash for Notes {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.storage, self.digest, &self.notes).hash(state);
    }
}

impl Notes {
    pub(crate) fn new_empty() -> Notes {
        let comments = Part {
            name: empty_text(),
            text: empty_comments_text(),
        };
        let drawing = Part {
            name: empty_text(),
            text: empty_vml_text(),
        };
        let mut hasher = DefaultHasher::new();
        (&comments.text, &drawing.text).hash(&mut hasher);
        Notes {
            comments,
            threaded: None,
            drawing,
            rel_ids: Vec::new(),
            beside: BesideNotes::AtMostTables,
            has_controls: false,
            storage: NotesStorage::New,
            drawing_links: DrawingLinks::SelfContained,
            notes: Vec::new(),
            shown: empty_notes(),
            digest: hasher.finish(),
        }
    }

    pub(crate) fn is_new(&self) -> bool {
        self.storage == NotesStorage::New
    }

    pub(crate) fn storage(&self) -> NotesStorage {
        self.storage
    }

    // No other drawing was read beside theirs, which counts as an image.
    pub(crate) fn own_the_only_drawing(&self) -> bool {
        self.storage == NotesStorage::InFile && self.beside == BesideNotes::AtMostTables
    }

    // Some note was written or changed since the file was read.
    pub(crate) fn holds_written_text(&self) -> bool {
        self.notes
            .iter()
            .any(|note| note.at.is_some() && note.rewritten.is_some())
    }

    pub(crate) fn can_write_whole(&self) -> bool {
        self.threaded.is_none()
            && !self.has_controls
            && self.drawing_links == DrawingLinks::SelfContained
    }

    pub(crate) fn texts(&self) -> impl Iterator<Item = &Arc<str>> {
        [&self.comments, &self.drawing]
            .into_iter()
            .chain(&self.threaded)
            .flat_map(|part| [&part.name, &part.text])
            .chain(self.notes.iter().flat_map(|note| {
                let author = match &note.source {
                    NoteSource::Read(_) => None,
                    NoteSource::Created { author } => author.as_ref(),
                };
                note.rewritten.iter().chain(author)
            }))
    }

    // Beside its texts.
    pub(crate) fn still_held(&self, weight: &mut Weight) {
        still_held_shown(&self.shown, weight);
    }

    // Beside its texts.
    pub(crate) fn weigh(&self, weight: &mut Weight) {
        weight.list(&self.notes);
        weight.list(&self.rel_ids);
        self.rel_ids.iter().for_each(|id| weight.string(id));
        weigh_shown(&self.shown, weight);
    }

    pub(crate) fn shown(&self) -> Arc<[CellNote]> {
        Arc::clone(&self.shown)
    }

    pub(crate) fn shown_slice(&self) -> &[CellNote] {
        &self.shown
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub(crate) fn has_note_at(&self, at: CellPos) -> bool {
        self.shown
            .binary_search_by_key(&(at.row, at.col), |note| (note.at.row, note.at.col))
            .is_ok()
    }

    pub(crate) fn drawing_of_notes_alone(&self) -> Option<&str> {
        (!self.has_controls && self.storage == NotesStorage::InFile)
            .then_some(self.drawing.name.as_ref())
    }

    pub(crate) fn rel_ids(&self) -> &[String] {
        &self.rel_ids
    }

    pub(crate) fn add(
        &mut self,
        at: CellPos,
        author: Option<&str>,
        text: &str,
    ) -> Result<(), EngineError> {
        if text.is_empty() {
            return Err(EngineError::Rejected("a note cannot be empty".to_string()));
        }
        let Err(insert_at) = self
            .shown
            .binary_search_by_key(&(at.row, at.col), |note| (note.at.row, note.at.col))
        else {
            return Err(EngineError::NoteExists);
        };
        let (author, body, author_utf16) = normalize_new_note(author, text);
        self.notes.push(Note {
            source: NoteSource::Created {
                author: author.clone(),
            },
            at: Some(at),
            rewritten: Some(Arc::clone(&body)),
            author_utf16,
        });
        let mut updated = Vec::with_capacity(self.shown.len() + 1);
        updated.extend_from_slice(&self.shown[..insert_at]);
        updated.push(CellNote {
            at,
            author,
            text: body,
            kind: NoteKind::Note,
            styled: false,
            thread: empty_thread(),
        });
        updated.extend_from_slice(&self.shown[insert_at..]);
        self.shown = Arc::from(updated);
        Ok(())
    }

    // None when the parts hold anything a rewrite could get wrong: a comment whose cell is
    // not certain, VML that is not well-formed or holds a shape of an unknown kind, shapes and comments
    // that do not pair one to one, or a threaded comment with no legacy note on its cell.
    // `drawing` is the one of the parts that shows them.
    pub(crate) fn read(parts: &NoteParts, drawing: &NotePart) -> Option<Notes> {
        let comments = Document::parse(&parts.comments.text).ok()?;
        let nodes = comment_nodes(&comments)?;
        let cells = nodes
            .iter()
            .copied()
            .map(cell_of)
            .collect::<Option<Vec<CellPos>>>()?;
        let by_cell: HashMap<CellPos, usize> = cells
            .iter()
            .enumerate()
            .map(|(index, cell)| (*cell, index))
            .collect();
        if by_cell.len() != cells.len() {
            return None;
        }
        let document = Document::parse(&drawing.text).ok()?;
        let in_drawing = shapes(&drawing.text, &document)?;
        let drawn: HashSet<CellPos> = in_drawing.notes.iter().map(|shape| shape.at).collect();
        if in_drawing.notes.len() != cells.len() || drawn.len() != cells.len() {
            return None;
        }
        if !cells.iter().all(|cell| drawn.contains(cell)) {
            return None;
        }
        let mut threads: HashMap<CellPos, Arc<[ThreadComment]>> = HashMap::new();
        if let Some(threaded) = &parts.threaded {
            let document = Document::parse(&threaded.text).ok()?;
            let mut in_cells: HashMap<CellPos, Vec<Node>> = HashMap::new();
            for node in threaded_nodes(&document)? {
                let cell = cell_of(node)?;
                if !by_cell.contains_key(&cell) {
                    return None;
                }
                in_cells.entry(cell).or_default().push(node);
            }
            let mut names = Names::of(&parts.persons);
            threads = in_cells
                .into_iter()
                .map(|(cell, nodes)| (cell, thread_of(nodes, &mut names)))
                .collect();
        }
        let authors = authors_of(&comments);
        let mut display: Vec<CellNote> = Vec::with_capacity(cells.len());
        let mut notes: Vec<Note> = Vec::with_capacity(cells.len());
        for (node, &at) in nodes.into_iter().zip(&cells) {
            if let Some(thread) = threads.remove(&at) {
                display.push(CellNote {
                    at,
                    author: None,
                    text: empty_text(),
                    kind: NoteKind::Threaded,
                    styled: false,
                    thread,
                });
                notes.push(Note {
                    source: NoteSource::Read(at),
                    at: Some(at),
                    rewritten: None,
                    author_utf16: 0,
                });
            } else {
                let (author, text, prefix_chars, author_utf16) =
                    split_author(note_text(node), author_of(node, &authors));
                let styled = note_is_styled(node, prefix_chars);
                display.push(CellNote {
                    at,
                    author,
                    text,
                    kind: NoteKind::Note,
                    styled,
                    thread: empty_thread(),
                });
                notes.push(Note {
                    source: NoteSource::Read(at),
                    at: Some(at),
                    rewritten: None,
                    author_utf16,
                });
            }
        }
        display.sort_by_key(|note| (note.at.row, note.at.col));
        let shown = if display.is_empty() {
            empty_notes()
        } else {
            Arc::from(display)
        };
        let mut hasher = DefaultHasher::new();
        for part in [&parts.comments, drawing]
            .into_iter()
            .chain(&parts.threaded)
        {
            (&part.name, &part.text).hash(&mut hasher);
        }
        let drawing_links = match vml_has_relationships(&drawing.text) {
            true => DrawingLinks::HasRelationships,
            false => DrawingLinks::SelfContained,
        };
        Some(Notes {
            comments: Part::of(&parts.comments),
            threaded: parts.threaded.as_ref().map(Part::of),
            drawing: Part::of(drawing),
            rel_ids: parts.note_ids.clone(),
            beside: match in_drawing.holds_controls {
                true => BesideNotes::Others,
                false => parts.beside,
            },
            has_controls: in_drawing.holds_controls,
            storage: NotesStorage::InFile,
            drawing_links,
            notes,
            shown,
            digest: hasher.finish(),
        })
    }

    pub(crate) fn shift(&mut self, op: LineOp) -> bool {
        let mut changed = false;
        for note in &mut self.notes {
            let next = note.at.and_then(|at| moved(at, op));
            if next != note.at {
                note.at = next;
                if next.is_none() {
                    note.rewritten = None;
                }
                changed = true;
            }
        }
        if changed {
            self.notes
                .retain(|note| matches!(note.source, NoteSource::Read(_)) || note.at.is_some());
            self.shown = moved_shown(&self.shown, |at| moved(at, op));
        }
        changed
    }

    // None when no note is on a row that moved.
    pub(crate) fn with_rows_moved(&self, moves: &RowMoves) -> Option<Notes> {
        let mut moved = self.clone();
        for note in &mut moved.notes {
            note.at = note.at.and_then(|at| moves.cell(at));
            if note.at.is_none() {
                note.rewritten = None;
            }
        }
        moved
            .notes
            .retain(|note| matches!(note.source, NoteSource::Read(_)) || note.at.is_some());
        if moved.notes == self.notes {
            return None;
        }
        moved.shown = moved_shown(&self.shown, |at| moves.cell(at));
        Some(moved)
    }

    pub(crate) fn apply_deleted(&mut self, deleted: &[CellPos], shown: Arc<[CellNote]>) {
        for note in &mut self.notes {
            if let Some(at) = note.at
                && deleted
                    .binary_search_by_key(&(at.row, at.col), |pos| (pos.row, pos.col))
                    .is_ok()
            {
                note.at = None;
                note.rewritten = None;
            }
        }
        self.notes
            .retain(|note| matches!(note.source, NoteSource::Read(_)) || note.at.is_some());
        self.shown = shown;
    }

    pub(crate) fn author_utf16_at(&self, at: CellPos) -> Option<usize> {
        self.notes
            .iter()
            .find(|note| note.at == Some(at))
            .map(|note| usize::from(note.author_utf16))
    }

    pub(crate) fn apply_edited(&mut self, at: CellPos, shown: Arc<[CellNote]>) {
        let text = shown
            .iter()
            .find(|note| note.at == at)
            .map(|note| Arc::clone(&note.text));
        if let Some(note) = self.notes.iter_mut().find(|note| note.at == Some(at)) {
            if text.is_none() {
                note.at = None;
            }
            note.rewritten = text;
        }
        self.notes
            .retain(|note| matches!(note.source, NoteSource::Read(_)) || note.at.is_some());
        self.shown = shown;
    }

    // Where every note stands now, so a save can tell whether the file holds them there.
    pub(crate) fn print(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    // The three parts with every note on its cell now, by part name as the package spells
    // it, lowercase. Only fails on parts that no longer read as they did when the workbook
    // was opened.
    pub(crate) fn parts(&self) -> Result<Vec<(String, Vec<u8>)>, EngineError> {
        self.render_parts(&self.comments.name, &self.drawing.name, None)
    }

    pub(crate) fn parts_as(
        &self,
        comments_name: &str,
        drawing_name: &str,
        shape_block: u32,
    ) -> Result<Vec<(String, Vec<u8>)>, EngineError> {
        self.render_parts(comments_name, drawing_name, Some(shape_block))
    }

    // Those read keep the blocks of their drawing wherever they are written.
    pub(crate) fn take_read_blocks(&self, blocks: &mut ShapeBlocks) {
        if !self.is_new() {
            blocks.take_those_of(&self.drawing.text);
        }
    }

    pub(crate) fn shape_block(&self, blocks: &mut ShapeBlocks) -> u32 {
        let read = match self.is_new() {
            true => None,
            false => blocks_of(&self.drawing.text).next(),
        };
        read.unwrap_or_else(|| blocks.take_free())
    }

    fn render_parts(
        &self,
        comments_name: &str,
        drawing_name: &str,
        new_shape_block: Option<u32>,
    ) -> Result<Vec<(String, Vec<u8>)>, EngineError> {
        let changed = || rejected("a notes part no longer reads as it did");
        let mut read_notes = Vec::new();
        let mut created_notes = Vec::new();
        for note in &self.notes {
            match &note.source {
                NoteSource::Read(read_at) => read_notes.push((*read_at, note)),
                NoteSource::Created { author } => {
                    if let (Some(at), Some(text)) = (note.at, note.rewritten.as_deref()) {
                        created_notes.push(CreatedNote {
                            at,
                            author: author.as_deref(),
                            text,
                        });
                    }
                }
            }
        }
        created_notes.sort_by_key(|note| (note.at.row, note.at.col));
        let mut parts = Vec::with_capacity(3);
        let comments = Document::parse(&self.comments.text).map_err(|_| changed())?;
        let nodes = comment_nodes(&comments).ok_or_else(changed)?;
        if nodes.len() != read_notes.len() {
            return Err(changed());
        }
        let authors = read_notes
            .iter()
            .any(|(_, note)| note.at.is_some() && note.rewritten.is_some())
            .then(|| authors_of(&comments));
        let mut edits = Vec::with_capacity(nodes.len());
        for (node, (_, note)) in nodes.into_iter().zip(&read_notes) {
            let Some(at) = note.at else {
                edits.push((node.range(), String::new()));
                continue;
            };
            edits.push((
                ref_value(&self.comments.text, node).ok_or_else(changed)?,
                at.to_string(),
            ));
            if let Some(new_text) = &note.rewritten {
                let authors = authors.as_deref().unwrap_or(&[]);
                edits.push(
                    replaced_text(&self.comments.text, node, authors, new_text)
                        .ok_or_else(changed)?,
                );
            }
        }
        let mut comments_xml = spliced(&self.comments.text, edits);
        if !created_notes.is_empty() {
            comments_xml =
                splice_added_comments(&comments_xml, &created_notes).ok_or_else(changed)?;
        }
        parts.push((comments_name.to_string(), comments_xml.into_bytes()));
        let now: HashMap<CellPos, Option<CellPos>> = read_notes
            .iter()
            .map(|(read_at, note)| (*read_at, note.at))
            .collect();
        if let Some(threaded) = &self.threaded {
            let document = Document::parse(&threaded.text).map_err(|_| changed())?;
            let edits = threaded_nodes(&document)
                .ok_or_else(changed)?
                .into_iter()
                .map(|node| {
                    let at = *now.get(&cell_of(node)?)?;
                    moved_ref(&threaded.text, node, at)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(changed)?;
            parts.push((
                threaded.name.to_string(),
                spliced(&threaded.text, edits).into_bytes(),
            ));
        }
        let drawing = Document::parse(&self.drawing.text).map_err(|_| changed())?;
        let edits = shapes(&self.drawing.text, &drawing)
            .ok_or_else(changed)?
            .notes
            .into_iter()
            .map(|shape| {
                let to = *now.get(&shape.at)?;
                Some(shape.moved(to))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(changed)?;
        let mut drawing_xml = spliced(&self.drawing.text, edits.concat());
        if let Some(block) = new_shape_block.filter(|_| self.is_new()) {
            drawing_xml = with_shape_block(&drawing_xml, block);
        }
        if !created_notes.is_empty() {
            drawing_xml = splice_added_shapes(&drawing_xml, &created_notes).ok_or_else(changed)?;
        }
        parts.push((drawing_name.to_string(), drawing_xml.into_bytes()));
        Ok(parts)
    }
}

pub(crate) fn shift_shown(shown: &[CellNote], op: LineOp) -> Option<Arc<[CellNote]>> {
    moved_shown_if_changed(shown, |at| moved(at, op))
}

pub(crate) fn reorder_shown(shown: &[CellNote], moves: &RowMoves) -> Option<Arc<[CellNote]>> {
    moved_shown_if_changed(shown, |at| moves.cell(at))
}

pub(crate) fn delete_shown(
    shown: &[CellNote],
    areas: &[zenkai_types::Range],
    merges: &[zenkai_types::Range],
    skipped: Option<&HashSet<u32>>,
) -> (NotesDeleted, Option<Arc<[CellNote]>>) {
    let hidden = |row: RowIdx| skipped.is_some_and(|rows| rows.contains(&row.get()));
    let mut deleted = Vec::new();
    let mut threads_kept = 0;
    for (place, row) in selected_notes(shown, areas, merges) {
        if hidden(row) {
            continue;
        }
        match shown[place].kind {
            NoteKind::Note => deleted.push(place),
            NoteKind::Threaded => threads_kept += 1,
        }
    }
    let next = (!deleted.is_empty()).then(|| {
        if deleted.len() == shown.len() {
            return empty_notes();
        }
        shown
            .iter()
            .enumerate()
            .filter(|(place, _)| deleted.binary_search(place).is_err())
            .map(|(_, note)| note.clone())
            .collect()
    });
    let outcome = NotesDeleted {
        deleted: deleted.iter().map(|&place| shown[place].at).collect(),
        threads_kept,
    };
    (outcome, next)
}

// What the edit did and, when it changed something, the notes after it.
type EditedNotes = (NoteEdit, Option<Arc<[CellNote]>>);

pub(crate) fn edit_shown(
    shown: &[CellNote],
    at: CellPos,
    text: &str,
    author_utf16: Option<usize>,
) -> Result<EditedNotes, EngineError> {
    let place = shown
        .binary_search_by_key(&(at.row, at.col), |note| (note.at.row, note.at.col))
        .map_err(|_| EngineError::NoteGone)?;
    let current = &shown[place];
    if current.kind != NoteKind::Note {
        return Err(EngineError::NoteGone);
    }
    // A text longer than the limit that nobody changed must not come back cut.
    if text == current.text.as_ref() {
        return Ok((NoteEdit::Unchanged, None));
    }
    let prefix_utf16 = author_utf16.unwrap_or_else(|| {
        current.author.as_deref().map_or(0, |author| {
            (author.encode_utf16().count() + 2).min(MAX_NOTE_UTF16)
        })
    });
    let max_utf16 = MAX_NOTE_UTF16.saturating_sub(prefix_utf16);
    let normalized = normalize_and_cut(text, max_utf16);
    if normalized == current.text.as_ref() {
        return Ok((NoteEdit::Unchanged, None));
    }
    if text.is_empty() {
        let next = if shown.len() == 1 {
            empty_notes()
        } else {
            shown
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != place)
                .map(|(_, note)| note.clone())
                .collect()
        };
        return Ok((NoteEdit::Deleted, Some(next)));
    }
    let mut updated = shown.to_vec();
    updated[place].text = Arc::from(normalized);
    updated[place].styled = false;
    Ok((NoteEdit::Written, Some(Arc::from(updated))))
}

pub(crate) fn normalize_and_cut(text: &str, max_utf16: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_utf16.saturating_mul(4)));
    let mut utf16 = 0;
    let mut pending_cr = false;
    for c in text.chars() {
        if pending_cr {
            pending_cr = false;
            if c == '\n' {
                continue;
            }
        }
        let pushed = match c {
            '\r' => {
                pending_cr = true;
                '\n'
            }
            other => other,
        };
        let units = pushed.len_utf16();
        if utf16 + units > max_utf16 {
            break;
        }
        out.push(pushed);
        utf16 += units;
    }
    out
}

fn cut_utf16(text: &str, max_utf16: usize) -> &str {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        let next = units + c.len_utf16();
        if next > max_utf16 {
            return &text[..byte];
        }
        units = next;
    }
    text
}

fn moved_shown_if_changed(
    shown: &[CellNote],
    move_cell: impl Fn(CellPos) -> Option<CellPos>,
) -> Option<Arc<[CellNote]>> {
    if shown.iter().all(|note| move_cell(note.at) == Some(note.at)) {
        return None;
    }
    Some(moved_shown(shown, move_cell))
}

fn moved_shown(
    shown: &[CellNote],
    move_cell: impl Fn(CellPos) -> Option<CellPos>,
) -> Arc<[CellNote]> {
    let mut moved: Vec<CellNote> = shown
        .iter()
        .filter_map(|note| {
            let at = move_cell(note.at)?;
            Some(CellNote { at, ..note.clone() })
        })
        .collect();
    if moved.is_empty() {
        return empty_notes();
    }
    moved.sort_by_key(|note| (note.at.row, note.at.col));
    Arc::from(moved)
}

struct BoundedText {
    text: String,
    chars: usize,
    pending_cr: bool,
}

impl BoundedText {
    fn new() -> BoundedText {
        BoundedText {
            text: String::new(),
            chars: 0,
            pending_cr: false,
        }
    }

    fn is_full(&self) -> bool {
        self.chars >= MAX_NOTE_CHARS
    }

    fn push_decoded(&mut self, raw: &str) {
        for c in decoded_xlsx_chars(raw) {
            if self.is_full() {
                return;
            }
            if self.pending_cr {
                self.pending_cr = false;
                if c == '\n' {
                    continue;
                }
            }
            let pushed = match c {
                '\r' => {
                    self.pending_cr = true;
                    '\n'
                }
                other => other,
            };
            self.text.push(pushed);
            self.chars += 1;
        }
    }

    fn finish(mut self) -> String {
        self.text.shrink_to_fit();
        self.text
    }
}

fn push_element_text(out: &mut BoundedText, node: Node) {
    for piece in node.children().filter(Node::is_text) {
        if let Some(text) = piece.text() {
            out.push_decoded(text);
            if out.is_full() {
                return;
            }
        }
    }
}

struct Author {
    raw: String,
    shown: Arc<str>,
}

fn clean_author(raw: &str) -> Arc<str> {
    let shown: String = raw
        .chars()
        .take(MAX_AUTHOR_CHARS)
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    Arc::from(shown)
}

fn authors_of(document: &Document) -> Vec<Author> {
    let Some(list) = document
        .root_element()
        .children()
        .find(|node| is(*node, MAIN, "authors"))
    else {
        return Vec::new();
    };
    list.children()
        .filter(|node| is(*node, MAIN, "author"))
        .map(|node| {
            let mut out = BoundedText::new();
            push_element_text(&mut out, node);
            let raw = out.finish();
            let shown = clean_author(&raw);
            Author { raw, shown }
        })
        .collect()
}

fn author_of<'a>(comment: Node, authors: &'a [Author]) -> Option<&'a Author> {
    let index: usize = comment.attribute("authorId")?.parse().ok()?;
    authors.get(index)
}

fn note_text(comment: Node) -> String {
    let Some(text) = comment.children().find(|node| is(*node, MAIN, "text")) else {
        return String::new();
    };
    let mut out = BoundedText::new();
    for child in text.children().filter(Node::is_element) {
        if is(child, MAIN, "t") {
            push_element_text(&mut out, child);
        } else if is(child, MAIN, "r") {
            for run_child in child.children().filter(|node| is(*node, MAIN, "t")) {
                push_element_text(&mut out, run_child);
                if out.is_full() {
                    break;
                }
            }
        }
        if out.is_full() {
            break;
        }
    }
    out.finish()
}

// The names of who wrote the threads of a sheet. Only those it uses are made ready: every sheet
// has the same list of people, which a file can make as long as it likes.
struct Names<'a> {
    persons: &'a HashMap<String, String>,
    ready: HashMap<String, Option<Arc<str>>>,
}

impl<'a> Names<'a> {
    fn of(persons: &'a HashMap<String, String>) -> Names<'a> {
        Names {
            persons,
            ready: HashMap::new(),
        }
    }

    fn of_person(&mut self, id: &str) -> Option<Arc<str>> {
        let id = id.to_ascii_lowercase();
        if let Some(name) = self.ready.get(&id) {
            return name.clone();
        }
        let name = self.persons.get(&id).and_then(|name| {
            let mut out = BoundedText::new();
            out.push_decoded(name);
            let shown = clean_author(&out.finish());
            (!shown.trim().is_empty()).then_some(shown)
        });
        self.ready.insert(id, name.clone());
        name
    }
}

// Some writers end a date with `Z` or leave out the zeros of its fraction, which Excel writes.
fn date_order(date: &str) -> &str {
    let date = date.trim_end_matches(['Z', 'z']);
    if date.contains('.') {
        date.trim_end_matches('0').trim_end_matches('.')
    } else {
        date
    }
}

// The first comment, then the replies by date. A reply without a date takes the one before it
// in the file, so it stays after it.
fn thread_of(nodes: Vec<Node>, names: &mut Names<'_>) -> Arc<[ThreadComment]> {
    let mut last = "";
    let mut ordered: Vec<(bool, &str, Node)> = nodes
        .into_iter()
        .map(|node| {
            let reply = node
                .attribute("parentId")
                .is_some_and(|parent| !parent.is_empty());
            let when = if reply {
                let when = node
                    .attribute("dT")
                    .filter(|date| !date.is_empty())
                    .map_or(last, date_order);
                last = when;
                when
            } else {
                ""
            };
            (reply, when, node)
        })
        .collect();
    ordered.sort_by_key(|&(reply, when, _)| (reply, when));
    ordered
        .into_iter()
        .map(|(_, _, node)| {
            let mut text = BoundedText::new();
            if let Some(body) = node.children().find(|child| is(*child, THREADED, "text")) {
                push_element_text(&mut text, body);
            }
            ThreadComment {
                author: node
                    .attribute("personId")
                    .and_then(|id| names.of_person(id)),
                text: Arc::from(text.finish()),
            }
        })
        .collect()
}

fn split_author(text: String, author: Option<&Author>) -> (Option<Arc<str>>, Arc<str>, usize, u16) {
    let Some(author) = author.filter(|author| !author.raw.is_empty()) else {
        return (None, Arc::from(text), 0, 0);
    };
    let Some(rest) = text
        .strip_prefix(author.raw.as_str())
        .and_then(|rest| rest.strip_prefix(":\n"))
    else {
        return (None, Arc::from(text), 0, 0);
    };
    let prefix_chars = author.raw.chars().count() + 2;
    let author_utf16 = (author.raw.encode_utf16().count() + 2).min(MAX_NOTE_UTF16) as u16;
    (
        Some(Arc::clone(&author.shown)),
        Arc::from(rest),
        prefix_chars,
        author_utf16,
    )
}

#[derive(Default, PartialEq, Eq)]
struct UsualLook<'a> {
    font: Option<&'a str>,
    family: Option<&'a str>,
    charset: Option<&'a str>,
    scheme: Option<&'a str>,
    size: Option<&'a str>,
    color: Option<UsualColor<'a>>,
}

#[derive(PartialEq, Eq)]
enum UsualColor<'a> {
    Indexed81,
    Theme(&'a str, Option<&'a str>),
    Auto,
}

fn run_usual_look<'a, 'input>(run: Node<'a, 'input>) -> Option<UsualLook<'a>> {
    let mut look = UsualLook::default();
    let Some(rpr) = run.children().find(|node| is(*node, MAIN, "rPr")) else {
        return Some(look);
    };
    for prop in rpr.children().filter(Node::is_element) {
        if prop.tag_name().namespace() != Some(MAIN) {
            return None;
        }
        match prop.tag_name().name() {
            "rFont" => look.font = prop.attribute("val"),
            "family" => look.family = prop.attribute("val"),
            "charset" => look.charset = prop.attribute("val"),
            "scheme" => look.scheme = prop.attribute("val"),
            "sz" => look.size = prop.attribute("val"),
            "color" => {
                if prop.attribute("rgb").is_some() {
                    return None;
                }
                look.color = if prop.attribute("indexed") == Some("81") {
                    Some(UsualColor::Indexed81)
                } else if prop.attribute("indexed").is_some() {
                    return None;
                } else if let Some(theme) = prop.attribute("theme") {
                    Some(UsualColor::Theme(theme, prop.attribute("tint")))
                } else if matches!(prop.attribute("auto"), Some("1" | "true")) {
                    Some(UsualColor::Auto)
                } else {
                    return None;
                };
            }
            _ => return None,
        }
    }
    Some(look)
}

fn advance_body_text(node: Node, skip_chars: &mut usize, pending_cr: &mut bool) -> bool {
    let mut has_body = false;
    for piece in node.children().filter(Node::is_text) {
        let Some(raw) = piece.text() else {
            continue;
        };
        for c in decoded_xlsx_chars(raw) {
            if *pending_cr {
                *pending_cr = false;
                if c == '\n' {
                    continue;
                }
            }
            if c == '\r' {
                *pending_cr = true;
            }
            if *skip_chars > 0 {
                *skip_chars -= 1;
            } else {
                has_body = true;
            }
        }
    }
    has_body
}

fn note_is_styled(comment: Node, mut skip_chars: usize) -> bool {
    let Some(text) = comment.children().find(|node| is(*node, MAIN, "text")) else {
        return false;
    };
    let mut first_look: Option<UsualLook<'_>> = None;
    let mut pending_cr = false;
    for child in text.children().filter(Node::is_element) {
        if is(child, MAIN, "t") {
            advance_body_text(child, &mut skip_chars, &mut pending_cr);
            continue;
        }
        if !is(child, MAIN, "r") {
            continue;
        }
        let mut has_body = false;
        for t in child.children().filter(|node| is(*node, MAIN, "t")) {
            has_body |= advance_body_text(t, &mut skip_chars, &mut pending_cr);
        }
        if !has_body {
            continue;
        }
        let Some(look) = run_usual_look(child) else {
            return true;
        };
        match &first_look {
            Some(first) if first != &look => return true,
            None => first_look = Some(look),
            Some(_) => {}
        }
    }
    false
}

pub(crate) fn element_prefix<'a>(xml: &'a str, node: Node) -> &'a str {
    let tag = xml.get(node.range()).unwrap_or_default();
    let after_lt = tag.strip_prefix('<').unwrap_or_default();
    let name_end = after_lt
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'))
        .unwrap_or(after_lt.len());
    let name = &after_lt[..name_end];
    match name.rfind(':') {
        Some(colon) => &name[..=colon],
        None => "",
    }
}

fn run_has_text(run: Node) -> bool {
    run.children()
        .filter(|node| is(*node, MAIN, "t"))
        .flat_map(|t| t.children().filter(Node::is_text))
        .any(|piece| piece.text().is_some_and(|s| !s.is_empty()))
}

fn run_rpr<'a>(xml: &'a str, run: Node) -> Option<&'a str> {
    let rpr = run.children().find(|node| is(*node, MAIN, "rPr"))?;
    xml.get(rpr.range())
}

fn needs_space_preserve(text: &str) -> bool {
    text.starts_with(char::is_whitespace)
        || text.ends_with(char::is_whitespace)
        || text.contains('\n')
}

pub(crate) fn write_t(out: &mut String, prefix: &str, text: &str) {
    out.push('<');
    out.push_str(prefix);
    out.push('t');
    if needs_space_preserve(text) {
        out.push_str(r#" xml:space="preserve""#);
    }
    out.push('>');
    out.push_str(&escape_xml(text));
    out.push_str("</");
    out.push_str(prefix);
    out.push_str("t>");
}

fn write_run(out: &mut String, prefix: &str, rpr: Option<&str>, bold_default: bool, text: &str) {
    out.push('<');
    out.push_str(prefix);
    out.push_str("r>");
    if let Some(rpr) = rpr {
        out.push_str(rpr);
    } else if bold_default {
        out.push('<');
        out.push_str(prefix);
        out.push_str("rPr><");
        out.push_str(prefix);
        out.push_str("b/></");
        out.push_str(prefix);
        out.push_str("rPr>");
    }
    write_t(out, prefix, text);
    out.push_str("</");
    out.push_str(prefix);
    out.push_str("r>");
}

fn replaced_text(xml: &str, comment: Node, authors: &[Author], new_text: &str) -> Option<Replaced> {
    let text_node = comment.children().find(|node| is(*node, MAIN, "text"));
    let prefix = text_node.map_or_else(
        || element_prefix(xml, comment),
        |node| element_prefix(xml, node),
    );
    let original_text = note_text(comment);
    let raw_author = author_of(comment, authors)
        .filter(|author| !author.raw.is_empty())
        .filter(|author| {
            original_text
                .strip_prefix(author.raw.as_str())
                .and_then(|rest| rest.strip_prefix(":\n"))
                .is_some()
        })
        .map(|author| author.raw.as_str());
    let runs: Vec<Node> = text_node
        .into_iter()
        .flat_map(|node| node.children())
        .filter(|node| is(*node, MAIN, "r"))
        .collect();

    let mut built = String::new();
    built.push('<');
    built.push_str(prefix);
    built.push_str("text>");
    if let Some(author) = raw_author {
        let first_rpr = runs.first().and_then(|run| run_rpr(xml, *run));
        let last_rpr = runs
            .iter()
            .rev()
            .find(|run| run_has_text(**run))
            .and_then(|run| run_rpr(xml, *run));
        let author_line = format!("{author}:");
        let author_cut = cut_utf16(&author_line, MAX_NOTE_UTF16);
        let used = author_cut.encode_utf16().count();
        let body = format!("\n{new_text}");
        let body_cut = cut_utf16(&body, MAX_NOTE_UTF16.saturating_sub(used));
        write_run(&mut built, prefix, first_rpr, true, author_cut);
        write_run(&mut built, prefix, last_rpr, false, body_cut);
    } else if !runs.is_empty() {
        let first_rpr = runs
            .iter()
            .find(|run| run_has_text(**run))
            .and_then(|run| run_rpr(xml, *run));
        let body_cut = cut_utf16(new_text, MAX_NOTE_UTF16);
        write_run(&mut built, prefix, first_rpr, false, body_cut);
    } else {
        let body_cut = cut_utf16(new_text, MAX_NOTE_UTF16);
        write_t(&mut built, prefix, body_cut);
    }
    built.push_str("</");
    built.push_str(prefix);
    built.push_str("text>");

    if let Some(text_node) = text_node {
        return Some((text_node.range(), built));
    }
    let comment_range = comment.range();
    let raw_comment = xml.get(comment_range.clone())?;
    if let Some(close) = raw_comment.rfind("</") {
        let at = comment_range.start + close;
        Some((at..at, built))
    } else if raw_comment.ends_with("/>") {
        let slash = comment_range.end - 2;
        let comment_prefix = element_prefix(xml, comment);
        Some((
            slash..comment_range.end,
            format!(">{built}</{comment_prefix}comment>"),
        ))
    } else {
        None
    }
}

fn moved(at: CellPos, op: LineOp) -> Option<CellPos> {
    match op.axis {
        LineAxis::Row => {
            let row = RowIdx::new(moved_line(at.row.get(), op)?)?;
            Some(CellPos::new(row, at.col))
        }
        LineAxis::Column => {
            let column = u16::try_from(moved_line(u32::from(at.col.get()), op)?).ok()?;
            Some(CellPos::new(at.row, ColIdx::new(column)?))
        }
    }
}

// None for a line the operation deleted.
fn moved_line(index: u32, op: LineOp) -> Option<u32> {
    if index < op.at {
        return Some(index);
    }
    match op.change {
        LineChange::Insert => index.checked_add(op.count),
        LineChange::Delete if index - op.at < op.count => None,
        LineChange::Delete => Some(index - op.count),
    }
}

// Every element in the comment list, which must all be comments.
fn comment_nodes<'a, 'input>(document: &'a Document<'input>) -> Option<Vec<Node<'a, 'input>>> {
    let root = document.root_element();
    if !is(root, MAIN, "comments") {
        return None;
    }
    let list = only_child(root, MAIN, "commentList")?;
    list.children()
        .filter(Node::is_element)
        .map(|node| is(node, MAIN, "comment").then_some(node))
        .collect()
}

// Every threaded comment, replies included; an extension list is the only other element.
fn threaded_nodes<'a, 'input>(document: &'a Document<'input>) -> Option<Vec<Node<'a, 'input>>> {
    let root = document.root_element();
    if !is(root, THREADED, "ThreadedComments") {
        return None;
    }
    root.children()
        .filter(|node| node.is_element() && node.tag_name().name() != "extLst")
        .map(|node| is(node, THREADED, "threadedComment").then_some(node))
        .collect()
}

// Only a single cell written as Excel writes it: a reference spelled any other way may be
// read differently by another application.
fn cell_of(node: Node) -> Option<CellPos> {
    let reference = node.attribute("ref")?;
    let cell = CellPos::parse_a1(reference)?;
    (cell.to_string() == reference).then_some(cell)
}

// The edit that puts the element's ref on `at`, or cuts the element out when its cell went.
fn moved_ref(text: &str, node: Node, at: Option<CellPos>) -> Option<Replaced> {
    match at {
        Some(at) => Some((ref_value(text, node)?, at.to_string())),
        None => Some((node.range(), String::new())),
    }
}

// The quoted value of the element's ref attribute in the text it was parsed from.
pub(crate) fn ref_value(text: &str, node: Node) -> Option<Range<usize>> {
    let start = node
        .attributes()
        .find(|attribute| attribute.namespace().is_none() && attribute.name() == "ref")?
        .position();
    let equals = start + text.get(start..)?.find('=')? + 1;
    let after = text.get(equals..)?;
    let open = equals + (after.len() - after.trim_start().len());
    let quote = char::from(*text.as_bytes().get(open)?);
    if quote != '"' && quote != '\'' {
        return None;
    }
    let value = open + 1;
    Some(value..value + text.get(value..)?.find(quote)?)
}

// `text` with each range replaced; the ranges never overlap.
pub(crate) fn spliced(text: &str, mut edits: Vec<Replaced>) -> String {
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (range, replacement) in edits {
        out.push_str(&text[from..range.start]);
        out.push_str(&replacement);
        from = range.end;
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use zenkai_types::{CellNote, CellPos, LineAxis, LineChange, LineOp, NoteKind, ThreadComment};
    use zenkai_xlsx_reader::{BesideNotes, NotePart, NoteParts, VmlDrawing};

    use crate::kept_beside::Weight;

    use super::{MAX_AUTHOR_CHARS, MAX_NOTE_CHARS, Notes, moved_line};

    const COMMENTS: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
        r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision">"#,
        r#"<authors><author>me</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0" shapeId="0" xr:uid="{AA}"><text><t>first</t></text></comment>"#,
        "\n",
        r#"<comment authorId="0" ref = 'C5'><text><r><rPr><b/></rPr><t>second</t></r></text></comment>"#,
        r#"</commentList></comments>"#
    );
    const THREADED: &str = concat!(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<threadedComment ref="B2" id="{AA}"><text>first</text></threadedComment>"#,
        r#"<threadedComment ref="B2" id="{AB}" parentId="{AA}"><text>reply</text></threadedComment>"#,
        r#"<threadedComment ref="C5" id="{AC}"><text>second</text></threadedComment>"#,
        r#"</ThreadedComments>"#
    );

    fn shape(id: u32, row: u32, column: u32, extra: &str) -> String {
        format!(
            concat!(
                r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style='width:300pt'>"##,
                r#"<v:textbox><div style='text-align:left'></div></v:textbox>"#,
                r#"<x:ClientData ObjectType="Note"><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor>"#,
                r#"<x:Row>{}</x:Row><x:Column>{}</x:Column>{}</x:ClientData></v:shape>"#
            ),
            id, row, column, extra
        )
    }

    fn drawing(shapes: &str) -> String {
        format!(
            concat!(
                r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
                r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
                r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
                r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
                r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#
            ),
            shapes
        )
    }

    fn two_shapes() -> String {
        drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, ""),
            shape(1026, 4, 2, "<x:Visible/>")
        ))
    }

    fn parts(comments: &str, vml: &str, threaded: Option<&str>) -> NoteParts {
        let part = |name: &str, text: &str| NotePart {
            name: name.to_string(),
            text: text.to_string(),
        };
        NoteParts {
            comments: part("xl/comments1.xml", comments),
            drawing: VmlDrawing {
                id: "rId1".to_string(),
                part: part("xl/drawings/vmldrawing1.vml", vml),
            },
            other_drawing: None,
            threaded: threaded.map(|text| part("xl/threadedcomments/threadedcomment1.xml", text)),
            persons: Arc::default(),
            note_ids: vec!["rId1".to_string(), "rId2".to_string()],
            table_ids: Vec::new(),
            beside: BesideNotes::AtMostTables,
        }
    }

    fn read(parts: &NoteParts) -> Option<Notes> {
        Notes::read(parts, &parts.drawing.part)
    }

    fn op(axis: LineAxis, change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis,
            change,
            at,
            count,
        }
    }

    fn parts_written(notes: &Notes) -> Vec<(String, String)> {
        notes
            .parts()
            .unwrap()
            .into_iter()
            .map(|(name, bytes)| (name, String::from_utf8(bytes).unwrap()))
            .collect()
    }

    fn cells_of_shapes(vml: &str) -> Vec<(String, String, bool)> {
        let document = roxmltree::Document::parse(vml).unwrap();
        document
            .descendants()
            .filter(|node| node.tag_name().name() == "ClientData")
            .map(|data| {
                let text = |name: &str| {
                    data.children()
                        .find(|child| child.tag_name().name() == name)
                        .and_then(|child| child.text())
                        .unwrap_or_default()
                        .to_string()
                };
                let visible = data
                    .children()
                    .any(|child| child.tag_name().name() == "Visible");
                (text("Row"), text("Column"), visible)
            })
            .collect()
    }

    #[test]
    fn notes_not_moved_are_written_as_read() {
        let notes = read(&parts(COMMENTS, &two_shapes(), Some(THREADED))).unwrap();
        let written = parts_written(&notes);
        assert_eq!(
            written[0],
            ("xl/comments1.xml".to_string(), COMMENTS.to_string())
        );
        assert_eq!(written[1].1, THREADED);
        assert_eq!(
            written[2],
            ("xl/drawings/vmldrawing1.vml".to_string(), two_shapes())
        );
    }

    #[test]
    fn notes_move_with_their_cells_and_go_with_deleted_ones() {
        let mut notes = read(&parts(COMMENTS, &two_shapes(), Some(THREADED))).unwrap();
        let before = notes.print();
        notes.shift(op(LineAxis::Row, LineChange::Insert, 0, 2));
        notes.shift(op(LineAxis::Column, LineChange::Insert, 2, 1));
        assert_ne!(notes.print(), before);
        let written = parts_written(&notes);
        assert_eq!(
            written[0].1,
            COMMENTS
                .replace(r#"ref="B2""#, r#"ref="B4""#)
                .replace("ref = 'C5'", "ref = 'D7'")
        );
        assert_eq!(
            written[1].1,
            THREADED
                .replace(r#"ref="B2""#, r#"ref="B4""#)
                .replace(r#"ref="C5""#, r#"ref="D7""#)
        );
        assert_eq!(
            cells_of_shapes(&written[2].1),
            [
                ("3".to_string(), "1".to_string(), false),
                ("6".to_string(), "3".to_string(), true)
            ]
        );

        notes.shift(op(LineAxis::Row, LineChange::Delete, 2, 2));
        let written = parts_written(&notes);
        assert!(!written[0].1.contains("first"), "{}", written[0].1);
        assert!(written[0].1.contains("ref = 'D5'"), "{}", written[0].1);
        assert!(
            written[0]
                .1
                .contains("<authors><author>me</author></authors>")
        );
        assert_eq!(
            written[1].1,
            concat!(
                r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
                r#"<threadedComment ref="D5" id="{AC}"><text>second</text></threadedComment>"#,
                r#"</ThreadedComments>"#
            )
        );
        assert_eq!(
            cells_of_shapes(&written[2].1),
            [("4".to_string(), "3".to_string(), true)]
        );
        assert!(written[2].1.contains(r#"id="_x0000_s1026""#));
        assert!(written[2].1.contains(r#"<o:idmap v:ext="edit" data="1"/>"#));
    }

    #[test]
    fn every_note_deleted_leaves_empty_parts() {
        let mut notes = read(&parts(COMMENTS, &two_shapes(), None)).unwrap();
        notes.shift(op(LineAxis::Column, LineChange::Delete, 0, 5));
        let written = parts_written(&notes);
        assert!(
            written[0].1.contains("<commentList>\n</commentList>"),
            "{}",
            written[0].1
        );
        assert!(cells_of_shapes(&written[1].1).is_empty());
    }

    #[test]
    fn vml_that_is_not_well_formed_keeps_no_notes() {
        let unclosed = two_shapes().replace("</div>", "<br></div>");
        assert!(read(&parts(COMMENTS, &unclosed, None)).is_none());
    }

    #[test]
    fn a_control_in_the_drawing_stays_while_the_notes_move() {
        for kind in ["Button", "Checkbox", "Drop"] {
            let kind = format!("\"{kind}\"");
            let control = shape(1027, 9, 9, "").replace("\"Note\"", &kind);
            let vml = two_shapes().replace("</xml>", &format!("{control}</xml>"));
            let mut notes = read(&parts(COMMENTS, &vml, None)).unwrap();
            assert_eq!(notes.beside, BesideNotes::Others);
            notes.shift(op(LineAxis::Row, LineChange::Delete, 0, 6));
            let written = parts_written(&notes);
            assert!(written[1].1.contains(&control), "{kind}");
            assert!(!written[1].1.contains("\"Note\""), "{kind}");
        }
    }

    #[test]
    fn vml_holding_shapes_of_an_unknown_kind_keeps_no_notes() {
        let other = shape(1027, 9, 9, "");
        let button = other.replace("\"Note\"", "\"Button\"");
        for unknown in [
            "<v:rect/>".to_string(),
            other.replace("\"Note\"", "\"Gadget\""),
            other.replace("\"Note\"", "\"button\""),
            other.replace(r#" ObjectType="Note""#, ""),
            button.replace("</v:shape>", &format!("{other}</v:shape>")),
            format!("<v:group>{button}</v:group>"),
        ] {
            let vml = two_shapes().replace("</xml>", &format!("{unknown}</xml>"));
            assert_ne!(vml, two_shapes());
            assert!(read(&parts(COMMENTS, &vml, None)).is_none(), "{unknown}");
        }
        let grouped = drawing(&format!(
            "<v:group>{}{}</v:group>",
            shape(1025, 1, 1, ""),
            shape(1026, 4, 2, "")
        ));
        assert!(read(&parts(COMMENTS, &grouped, None)).is_none());
    }

    #[test]
    fn a_note_that_moves_keeps_how_it_looks_and_its_box_moves_with_it() {
        let mut notes = read(&parts(COMMENTS, &two_shapes(), None)).unwrap();
        notes.shift(op(LineAxis::Row, LineChange::Insert, 2, 3));
        let written = parts_written(&notes);
        let second = shape(1026, 4, 2, "<x:Visible/>");
        let moved = second
            .replace("<x:Row>4<", "<x:Row>7<")
            .replace("1, 2, 3, 4, 5, 6, 7, 8", "1, 2, 6, 4, 5, 6, 10, 8");
        assert_eq!(written[1].1, two_shapes().replace(&second, &moved));
    }

    // What only whoever shows the notes reads is written back as odd as the file had it.
    #[test]
    fn a_drawing_with_repeated_numbers_or_an_odd_visible_changes_only_where_its_note_is() {
        let vml = drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, "<x:Visible>maybe</x:Visible>"),
            shape(1025, 4, 2, "<x:Visible/><x:Visible>False</x:Visible>")
        ))
        .replace(r#" data="1""#, "");
        let mut notes = read(&parts(COMMENTS, &vml, None)).unwrap();
        assert_eq!(parts_written(&notes)[1].1, vml);
        notes.shift(op(LineAxis::Row, LineChange::Insert, 2, 3));
        let moved = vml.replace("<x:Row>4<", "<x:Row>7<");
        let (first, second) = moved.split_at(moved.find("<x:Row>1<").unwrap());
        let second = second.replace("1, 2, 3, 4, 5, 6, 7, 8", "1, 2, 6, 4, 5, 6, 10, 8");
        assert_eq!(parts_written(&notes)[1].1, format!("{first}{second}"));
    }

    #[test]
    fn a_shape_without_a_box_moves_without_one() {
        let anchor = "<x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor>";
        let without = two_shapes().replace(anchor, "");
        let mut notes = read(&parts(COMMENTS, &without, None)).unwrap();
        notes.shift(op(LineAxis::Row, LineChange::Insert, 0, 1));
        let written = parts_written(&notes);
        assert_eq!(
            written[1].1,
            without
                .replace("<x:Row>1<", "<x:Row>2<")
                .replace("<x:Row>4<", "<x:Row>5<")
        );
    }

    #[test]
    fn a_shape_whose_cell_or_box_cannot_be_replaced_keeps_no_notes() {
        for (held, instead) in [
            ("<x:Row>4<", "<x:Row>4<!-- -->0<"),
            ("<x:Row>4<", "<x:Row>4, 4<"),
            ("<x:Row>4<", "<x:Row><"),
            ("<x:Column>2<", "<x:Column>-2<"),
            ("5, 6, 7, 8<", "5, 6, 7<"),
            ("5, 6, 7, 8<", "5, 6, 7, high<"),
            ("</x:Anchor>", "</x:Anchor><x:Anchor>1</x:Anchor>"),
        ] {
            let vml = two_shapes().replace(held, instead);
            assert_ne!(vml, two_shapes());
            assert!(read(&parts(COMMENTS, &vml, None)).is_none(), "{instead}");
        }
    }

    #[test]
    fn comment_and_shape_counts_that_differ_keep_no_notes() {
        let one_shape = drawing(&shape(1025, 1, 1, ""));
        assert!(read(&parts(COMMENTS, &one_shape, None)).is_none());
        let elsewhere = drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, ""),
            shape(1026, 9, 9, "")
        ));
        assert!(read(&parts(COMMENTS, &elsewhere, None)).is_none());
        let same_cell = drawing(&format!(
            "{}{}",
            shape(1025, 1, 1, ""),
            shape(1026, 1, 1, "")
        ));
        assert!(read(&parts(COMMENTS, &same_cell, None)).is_none());
    }

    #[test]
    fn a_threaded_comment_without_its_legacy_note_keeps_no_notes() {
        let orphan = THREADED.replace(r#"ref="C5""#, r#"ref="E9""#);
        assert!(read(&parts(COMMENTS, &two_shapes(), Some(&orphan))).is_none());
        let foreign = THREADED.replace("</ThreadedComments>", "<other/></ThreadedComments>");
        assert!(read(&parts(COMMENTS, &two_shapes(), Some(&foreign))).is_none());
    }

    #[test]
    fn a_comment_whose_cell_is_not_certain_keeps_no_notes() {
        for reference in ["B2:B3", "$B$2", "b2", " B2", "B0", "XFE1"] {
            let comments = COMMENTS.replace(r#"ref="B2""#, &format!(r#"ref="{reference}""#));
            assert!(
                read(&parts(&comments, &two_shapes(), None)).is_none(),
                "{reference}"
            );
        }
        let twice = COMMENTS.replace("ref = 'C5'", "ref = 'B2'");
        assert!(read(&parts(&twice, &two_shapes(), None)).is_none());
    }

    #[test]
    fn lines_past_the_sheet_or_deleted_take_their_notes() {
        let insert = |at, count| op(LineAxis::Row, LineChange::Insert, at, count);
        let delete = |at, count| op(LineAxis::Row, LineChange::Delete, at, count);
        assert_eq!(moved_line(4, insert(5, 3)), Some(4));
        assert_eq!(moved_line(5, insert(5, 3)), Some(8));
        assert_eq!(moved_line(4, delete(5, 3)), Some(4));
        assert_eq!(moved_line(7, delete(5, 3)), None);
        assert_eq!(moved_line(8, delete(5, 3)), Some(5));
        assert_eq!(moved_line(u32::MAX, insert(0, 1)), None);
        let mut notes = read(&parts(COMMENTS, &two_shapes(), None)).unwrap();
        notes.shift(insert(2, 1_048_572));
        let written = parts_written(&notes);
        assert!(written[0].1.contains(r#"ref="B2""#));
        assert!(!written[0].1.contains("second"));
    }

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn comments_doc(authors: Option<&str>, comments: &str) -> String {
        let authors = authors.map_or_else(String::new, |list| format!("<authors>{list}</authors>"));
        format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                r#"{}<commentList>{}</commentList></comments>"#
            ),
            authors, comments
        )
    }

    fn vml_for(cells: &[&str]) -> String {
        let shapes: String = cells
            .iter()
            .enumerate()
            .map(|(index, a1)| {
                let pos = at(a1);
                shape(
                    1025 + index as u32,
                    pos.row.get(),
                    u32::from(pos.col.get()),
                    "",
                )
            })
            .collect();
        drawing(&shapes)
    }

    fn note(a1: &str, author: Option<&str>, text: &str, kind: NoteKind) -> CellNote {
        CellNote {
            at: at(a1),
            author: author.map(Arc::from),
            text: Arc::from(text),
            kind,
            styled: false,
            thread: super::empty_thread(),
        }
    }

    #[test]
    fn author_line_split_removes_matching_author_prefix() {
        let comments = comments_doc(
            Some("<author>Alice</author><author>Bob &amp; Co_x0021_</author>"),
            concat!(
                r#"<comment ref="A1" authorId="0"><text>"#,
                r#"<r><rPr><b/></rPr><t>Alice:</t></r>"#,
                r#"<r><t xml:space="preserve">&#10;Check this</t></r>"#,
                r#"</text></comment>"#,
                r#"<comment ref="A2" authorId="0"><text><t>Alice:&#13;&#10;</t></text></comment>"#,
                r#"<comment ref="A3" authorId="0"><text><t>Alice: no break</t></text></comment>"#,
                r#"<comment ref="A4" authorId="1"><text><t>Bob &amp; Co!:&#10;Line 1&#10;Line 2</t></text></comment>"#,
            ),
        );
        let notes = read(&parts(&comments, &vml_for(&["A1", "A2", "A3", "A4"]), None)).unwrap();
        assert_eq!(
            &*notes.shown(),
            [
                note("A1", Some("Alice"), "Check this", NoteKind::Note),
                note("A2", Some("Alice"), "", NoteKind::Note),
                note("A3", None, "Alice: no break", NoteKind::Note),
                note("A4", Some("Bob & Co!"), "Line 1\nLine 2", NoteKind::Note),
            ]
        );
    }

    #[test]
    fn author_absent_or_different_keeps_text_whole() {
        let with_authors = comments_doc(
            Some("<author>Alice</author><author></author>"),
            concat!(
                r#"<comment ref="A1" authorId="0"><text><t>Bob:&#10;hello</t></text></comment>"#,
                r#"<comment ref="A2"><text><t>Alice:&#10;no id</t></text></comment>"#,
                r#"<comment ref="A3" authorId="9"><text><t>Alice:&#10;out of range</t></text></comment>"#,
                r#"<comment ref="A4" authorId="1"><text><t>:&#10;empty author</t></text></comment>"#,
            ),
        );
        let notes = read(&parts(
            &with_authors,
            &vml_for(&["A1", "A2", "A3", "A4"]),
            None,
        ))
        .unwrap();
        assert_eq!(
            &*notes.shown(),
            [
                note("A1", None, "Bob:\nhello", NoteKind::Note),
                note("A2", None, "Alice:\nno id", NoteKind::Note),
                note("A3", None, "Alice:\nout of range", NoteKind::Note),
                note("A4", None, ":\nempty author", NoteKind::Note),
            ]
        );

        let no_authors = comments_doc(
            None,
            r#"<comment ref="A1" authorId="0"><text><t>Alice:&#10;missing list</t></text></comment>"#,
        );
        let notes = read(&parts(&no_authors, &vml_for(&["A1"]), None)).unwrap();
        assert_eq!(
            &*notes.shown(),
            [note("A1", None, "Alice:\nmissing list", NoteKind::Note)]
        );
    }

    #[test]
    fn runs_line_breaks_escapes_and_phonetic_runs_are_parsed_for_display() {
        let comments = comments_doc(
            Some("<author>me</author>"),
            concat!(
                r#"<comment ref="A1" authorId="0"><text>"#,
                r#"<r><t>one</t></r><r><rPr><i/></rPr><t> two</t></r>"#,
                r#"<rPh sb="0" eb="3"><t>ignored</t></rPh><phoneticPr fontId="0"/>"#,
                r#"</text></comment>"#,
                r#"<comment ref="A2" authorId="0"><text>"#,
                r#"<t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh>"#,
                r#"</text></comment>"#,
                r#"<comment ref="A3" authorId="0"><text>"#,
                "<r><t>a\r\nb\rc&#13;&#10;d&#13;</t></r>",
                r#"<r><t>&#10;e_x000D__x000A_f_x000D_g</t></r>"#,
                r#"</text></comment>"#,
                r#"<comment ref="A4" authorId="0"><text>"#,
                r#"<t>&amp;&lt;&gt;&quot;&apos;&#241; _x0041__x0001__x005F_x0001__xGGGG_</t>"#,
                r#"</text></comment>"#,
            ),
        );
        let notes = read(&parts(&comments, &vml_for(&["A1", "A2", "A3", "A4"]), None)).unwrap();
        assert_eq!(
            &*notes.shown(),
            [
                CellNote {
                    styled: true,
                    ..note("A1", None, "one two", NoteKind::Note)
                },
                note("A2", None, "東京", NoteKind::Note),
                note("A3", None, "a\nb\nc\nd\ne\nf\ng", NoteKind::Note),
                note("A4", None, "&<>\"'ñ A\x01_x0001__xGGGG_", NoteKind::Note),
            ]
        );
    }

    #[test]
    fn over_long_note_text_is_capped_for_display_and_kept_whole_for_save() {
        let long_ascii = "a".repeat(MAX_NOTE_CHARS + 500);
        let long_multibyte = "ñ".repeat(MAX_NOTE_CHARS + 500);
        let comments = comments_doc(
            Some("<author>me</author>"),
            &format!(
                concat!(
                    r#"<comment ref="A1" authorId="0"><text><t>{}</t></text></comment>"#,
                    r#"<comment ref="A2" authorId="0"><text><r><t>{}</t></r><r><t>tail</t></r></text></comment>"#,
                ),
                long_ascii, long_multibyte
            ),
        );
        let notes = read(&parts(&comments, &vml_for(&["A1", "A2"]), None)).unwrap();
        let shown = notes.shown();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].text.chars().count(), MAX_NOTE_CHARS);
        assert_eq!(shown[0].text.as_ref(), "a".repeat(MAX_NOTE_CHARS));
        assert_eq!(shown[1].text.chars().count(), MAX_NOTE_CHARS);
        assert_eq!(shown[1].text.as_ref(), "ñ".repeat(MAX_NOTE_CHARS));
        assert_eq!(parts_written(&notes)[0].1, comments);
    }

    #[test]
    fn threaded_comments_hide_placeholder_text_and_regular_notes_stay_plain() {
        let comments = comments_doc(
            Some("<author>tc</author><author>Alice</author>"),
            concat!(
                r#"<comment ref="B2" authorId="0"><text><t>[Threaded comment]&#10;&#10;Your version of Excel allows you to read this threaded comment.</t></text></comment>"#,
                r#"<comment ref="C5" authorId="1"><text><t>Alice:&#10;regular note</t></text></comment>"#,
            ),
        );
        let threaded = concat!(
            r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"<threadedComment ref="B2" id="{AA}"><text>first</text></threadedComment>"#,
            r#"</ThreadedComments>"#
        );
        let notes = read(&parts(&comments, &two_shapes(), Some(threaded))).unwrap();
        assert_eq!(
            &*notes.shown(),
            [
                CellNote {
                    thread: Arc::from([ThreadComment {
                        author: None,
                        text: Arc::from("first"),
                    }]),
                    ..note("B2", None, "", NoteKind::Threaded)
                },
                note("C5", Some("Alice"), "regular note", NoteKind::Note),
            ]
        );
    }

    #[test]
    fn shown_notes_are_ordered_by_row_then_column_and_reuse_their_arc() {
        let comments = comments_doc(
            Some("<author>me</author>"),
            concat!(
                r#"<comment ref="C5" authorId="0"><text><t>fourth</t></text></comment>"#,
                r#"<comment ref="A3" authorId="0"><text><t>third</t></text></comment>"#,
                r#"<comment ref="B2" authorId="0"><text><t>second</t></text></comment>"#,
                r#"<comment ref="A2" authorId="0"><text><t>first</t></text></comment>"#,
            ),
        );
        let mut notes = read(&parts(&comments, &vml_for(&["C5", "A3", "B2", "A2"]), None)).unwrap();
        let first = notes.shown();
        let second = notes.shown();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(
            &*first,
            [
                note("A2", None, "first", NoteKind::Note),
                note("B2", None, "second", NoteKind::Note),
                note("A3", None, "third", NoteKind::Note),
                note("C5", None, "fourth", NoteKind::Note),
            ]
        );
        notes.shift(op(LineAxis::Row, LineChange::Insert, 10, 1));
        assert!(Arc::ptr_eq(&first, &notes.shown()));
    }

    #[test]
    fn author_control_characters_become_spaces_and_length_is_capped() {
        let long_author = "ñ".repeat(MAX_AUTHOR_CHARS + 40);
        let comments = comments_doc(
            Some(&format!(
                "<author>Alice&#10;Smith&#9;_x0001_\u{2028}Jr\u{2029}II</author><author>{long_author}</author>"
            )),
            &format!(
                concat!(
                    r#"<comment ref="A1" authorId="0"><text><t>Alice&#10;Smith&#9;"#,
                    "_x0001_\u{2028}Jr\u{2029}II:&#10;body</t></text></comment>",
                    r#"<comment ref="A2" authorId="1"><text><t>{long_author}:&#10;long body</t></text></comment>"#,
                ),
                long_author = long_author
            ),
        );
        let notes = read(&parts(&comments, &vml_for(&["A1", "A2"]), None)).unwrap();
        let shown = notes.shown();
        assert_eq!(
            &*shown,
            [
                note("A1", Some("Alice Smith   Jr II"), "body", NoteKind::Note),
                note(
                    "A2",
                    Some(&"ñ".repeat(MAX_AUTHOR_CHARS)),
                    "long body",
                    NoteKind::Note
                ),
            ]
        );
    }

    #[test]
    fn weigh_counts_shown_notes_once_not_shared_with_the_workbook() {
        let long = "x".repeat(4_000);
        let comments = comments_doc(
            Some("<author>Alice</author>"),
            &format!(
                r#"<comment ref="B2" authorId="0"><text><t>Alice:&#10;{long}</t></text></comment>"#
            ),
        );
        let before = read(&parts(&comments, &vml_for(&["B2"]), None)).unwrap();
        let mut after = before.clone();

        let mut shared = Weight::default();
        after.still_held(&mut shared);
        before.weigh(&mut shared);

        after.shift(op(LineAxis::Row, LineChange::Insert, 0, 1));
        assert!(Arc::ptr_eq(&before.shown()[0].text, &after.shown()[0].text));
        assert!(Arc::ptr_eq(
            before.shown()[0].author.as_ref().unwrap(),
            after.shown()[0].author.as_ref().unwrap()
        ));
        let mut moved = Weight::default();
        after.still_held(&mut moved);
        before.weigh(&mut moved);
        assert!(moved.bytes() < shared.bytes() + long.len());

        let second_snapshot = after.clone();
        after.shift(op(LineAxis::Row, LineChange::Delete, 2, 1));
        assert!(after.shown().is_empty());
        let mut deleted = Weight::default();
        after.still_held(&mut deleted);
        before.weigh(&mut deleted);
        assert!(deleted.bytes() >= shared.bytes() + long.len());
        let once = deleted.bytes();
        second_snapshot.weigh(&mut deleted);
        assert!(deleted.bytes() < once + long.len());
    }

    #[test]
    fn weigh_and_print_track_rewritten_note_text() {
        let comments = comments_doc(
            Some("<author>Alice</author>"),
            r#"<comment ref="B2" authorId="0"><text><t>Alice:&#10;short</t></text></comment>"#,
        );
        let original = read(&parts(&comments, &vml_for(&["B2"]), None)).unwrap();
        let mut rewritten = original.clone();
        let long = "z".repeat(4_000);
        let (_, next) = super::edit_shown(
            rewritten.shown_slice(),
            at("B2"),
            &long,
            rewritten.author_utf16_at(at("B2")),
        )
        .unwrap();
        rewritten.apply_edited(at("B2"), next.unwrap());
        assert_ne!(rewritten.print(), original.print());

        let mut while_live = Weight::default();
        while_live.still_held(rewritten.texts());
        rewritten.still_held(&mut while_live);
        while_live.texts(rewritten.texts());
        rewritten.weigh(&mut while_live);
        assert!(while_live.bytes() < long.len());

        let mut once_superseded = Weight::default();
        once_superseded.still_held(original.texts());
        original.still_held(&mut once_superseded);
        once_superseded.texts(rewritten.texts());
        rewritten.weigh(&mut once_superseded);
        assert!(once_superseded.bytes() >= long.len());
        assert!(once_superseded.bytes() < 2 * long.len());
    }
}
