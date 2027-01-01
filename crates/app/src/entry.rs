use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{Kept, Stamp, Unsupported};
use zenkai_grid::ViewState;
use zenkai_i18n::t;
use zenkai_types::{SheetId, SheetZoom, WorkbookId};

use crate::csv_options::{CsvBinding, CsvOptions};
use crate::document::{CopyLacks, Document, FileJob};
use crate::notes_tab::NotesTab;
use crate::pdf::PdfPosition;
use crate::pdf_tab::PdfTab;
use crate::spaces::SpaceId;
use crate::text_document::{DocumentKind, TextDocument, ViewMode, text_name};
use crate::text_file::StampRecord;
use crate::text_zoom::TextZoom;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    NotLoaded,
    Loading,
    Missing,
}

#[derive(Clone, Debug)]
pub struct Link {
    pub id: WorkbookId,
    pub space: SpaceId,
    pub untitled: u32,
    pub path: Option<PathBuf>,
    // The autosaved copy holding unsaved work; loaded instead of `path`.
    pub recovery: Option<PathBuf>,
    pub dirty: bool,
    pub read_only: bool,
    pub unsupported: Vec<Unsupported>,
    pub copy_lacks: Option<CopyLacks>,
    pub sheet: SheetId,
    pub view: ViewState,
    pub size: Option<u64>,
    pub status: LinkStatus,
    // The session pointed at a recovery copy that could not be trusted or found.
    pub recovery_lost: bool,
    // Known once the workbook has been loaded; a link restored from a session works it out on load.
    pub origin: Option<FileOrigin>,
    pub kind: DocumentKind,
    pub mode: ViewMode,
    // How the file was read when the workbook is a CSV opened as itself; it loads through the
    // CSV reader and saves back as the same CSV.
    pub csv: Option<CsvBinding>,
    // The disk stamp a text's edits were based on, kept across a restart.
    pub base: Option<StampRecord>,
    pub pdf: PdfPosition,
    pub text_zoom: TextZoom,
    // Set while the workbook is out of memory by choice; a link restored from a session or
    // found in a folder never has it.
    pub rested: Option<Box<Rested>>,
}

// The file as the workbook last had it, to tell on the way back whether it changed while the
// workbook was out of memory. The stamp is the engine's, taken when the file was last read or
// written; without one, `at` is the file's modified time as the workbook knew it, or when it
// last looked, and a file modified after it is taken as changed.
#[derive(Clone, Copy, Debug)]
pub struct FileSeen {
    pub stamp: Option<Stamp>,
    pub at: SystemTime,
}

impl FileSeen {
    // Nothing is known of the file: any modification counts as a change, and the session
    // records no time for it rather than a made-up one.
    pub fn unknown() -> FileSeen {
        FileSeen {
            stamp: None,
            at: SystemTime::UNIX_EPOCH,
        }
    }

    // A file that could not be stamped is taken as unknown, so a save asks before replacing it.
    pub fn from_stamp(stamp: Option<Stamp>) -> FileSeen {
        stamp.map_or_else(FileSeen::unknown, |stamp| FileSeen {
            stamp: Some(stamp),
            at: stamp.modified(),
        })
    }

    pub fn of(path: &Path) -> FileSeen {
        let stamp = Stamp::of(path)
            .inspect_err(|error| tracing::warn!(%error, ?path, "could not stamp a file"))
            .ok();
        FileSeen::from_stamp(stamp)
    }

    pub fn changed(&self, now: Stamp) -> bool {
        match self.stamp {
            Some(seen) => seen != now,
            // A file put back from elsewhere can be older than the one it replaced.
            None => now.modified() != self.at,
        }
    }
}

// What reading a CSV file leaves for the document made of it.
pub struct CsvLoad {
    pub options: CsvOptions,
    pub seen: FileSeen,
    // The identity of the sheet the file was read into.
    pub sheet: Option<u32>,
}

// What a workbook left in memory when it went to disk with its undo history: where its dump
// is, and the few things the engine needs to save it as it would have.
#[derive(Clone, Debug)]
pub struct Hibernation {
    pub dump: PathBuf,
    pub kept: Kept,
    // `Document::restored` when it went to rest.
    pub restored: Option<Vec<Unsupported>>,
}

#[derive(Clone, Debug)]
pub struct Rested {
    pub file: FileSeen,
    pub hibernation: Option<Hibernation>,
    // By sheet position; empty in a link restored from a session, whose file has the say.
    pub zooms: Vec<SheetZoom>,
    // `Document::announced` and `Document::rules_left_out_told` when it went to rest.
    pub announced: bool,
    pub rules_left_out_told: bool,
}

pub fn display_name(path: Option<&Path>, untitled: u32) -> String {
    path.and_then(|path| path.file_name()).map_or_else(
        || t!("document.untitled", number = untitled),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl Link {
    pub fn name(&self) -> String {
        match self.kind {
            DocumentKind::Workbook => display_name(self.path.as_deref(), self.untitled),
            DocumentKind::Markdown | DocumentKind::Pdf => {
                text_name(self.path.as_deref(), self.untitled)
            }
            DocumentKind::WhatsNew => t!("whats_new.name").to_string(),
        }
    }
}

// What the list stores for a workbook that is not on screen.
pub enum Slot {
    Loaded(Box<Document>),
    Text(Box<TextDocument>),
    Pdf(Box<PdfTab>),
    Notes(Box<NotesTab>),
    Link(Box<Link>),
}

// A borrowed look at any workbook of the list, on screen or not.
#[derive(Clone, Copy)]
pub enum Entry<'a> {
    Loaded(&'a Document),
    Text(&'a TextDocument),
    Pdf(&'a PdfTab),
    Notes(&'a NotesTab),
    Link(&'a Link),
}

impl Slot {
    pub fn as_entry(&self) -> Entry<'_> {
        match self {
            Slot::Loaded(document) => Entry::Loaded(document),
            Slot::Text(text) => Entry::Text(text),
            Slot::Pdf(pdf) => Entry::Pdf(pdf),
            Slot::Notes(notes) => Entry::Notes(notes),
            Slot::Link(link) => Entry::Link(link),
        }
    }

    pub fn id(&self) -> WorkbookId {
        self.as_entry().id()
    }

    pub fn is_loaded(&self) -> bool {
        matches!(
            self,
            Slot::Loaded(_) | Slot::Text(_) | Slot::Pdf(_) | Slot::Notes(_)
        )
    }

    pub fn set_space(&mut self, space: SpaceId) {
        match self {
            Slot::Loaded(document) => document.space = space,
            Slot::Text(text) => text.space = space,
            Slot::Pdf(pdf) => pdf.space = space,
            Slot::Notes(notes) => notes.space = space,
            Slot::Link(link) => link.space = space,
        }
    }

    pub fn loaded_mut(&mut self) -> Option<&mut Document> {
        match self {
            Slot::Loaded(document) => Some(document),
            Slot::Text(_) | Slot::Pdf(_) | Slot::Notes(_) | Slot::Link(_) => None,
        }
    }
}

impl<'a> Entry<'a> {
    pub fn id(self) -> WorkbookId {
        match self {
            Entry::Loaded(document) => document.id,
            Entry::Text(text) => text.id,
            Entry::Pdf(pdf) => pdf.id,
            Entry::Notes(notes) => notes.id,
            Entry::Link(link) => link.id,
        }
    }

    pub fn space(self) -> SpaceId {
        match self {
            Entry::Loaded(document) => document.space,
            Entry::Text(text) => text.space,
            Entry::Pdf(pdf) => pdf.space,
            Entry::Notes(notes) => notes.space,
            Entry::Link(link) => link.space,
        }
    }

    pub fn path(self) -> Option<&'a Path> {
        match self {
            Entry::Loaded(document) => document.path.as_deref(),
            Entry::Text(text) => text.path.as_deref(),
            Entry::Pdf(pdf) => Some(pdf.path.as_path()),
            Entry::Notes(_) => None,
            Entry::Link(link) => link.path.as_deref(),
        }
    }

    pub fn untitled(self) -> u32 {
        match self {
            Entry::Loaded(document) => document.untitled(),
            Entry::Text(text) => text.untitled(),
            Entry::Pdf(_) | Entry::Notes(_) => 0,
            Entry::Link(link) => link.untitled,
        }
    }

    pub fn dirty(self) -> bool {
        match self {
            Entry::Loaded(document) => document.dirty,
            Entry::Text(text) => text.needs_recovery(),
            Entry::Pdf(_) | Entry::Notes(_) => false,
            Entry::Link(link) => link.dirty,
        }
    }

    pub fn name(self) -> String {
        match self {
            Entry::Loaded(document) => document.name(),
            Entry::Text(text) => text.name(),
            Entry::Pdf(pdf) => pdf.name(),
            Entry::Notes(notes) => notes.name(),
            Entry::Link(link) => link.name(),
        }
    }

    pub fn loaded(self) -> Option<&'a Document> {
        match self {
            Entry::Loaded(document) => Some(document),
            Entry::Text(_) | Entry::Pdf(_) | Entry::Notes(_) | Entry::Link(_) => None,
        }
    }

    pub fn text(self) -> Option<&'a TextDocument> {
        match self {
            Entry::Text(text) => Some(text),
            Entry::Loaded(_) | Entry::Pdf(_) | Entry::Notes(_) | Entry::Link(_) => None,
        }
    }

    pub fn pdf(self) -> Option<&'a PdfTab> {
        match self {
            Entry::Pdf(pdf) => Some(pdf),
            Entry::Loaded(_) | Entry::Text(_) | Entry::Notes(_) | Entry::Link(_) => None,
        }
    }

    pub fn notes(self) -> Option<&'a NotesTab> {
        match self {
            Entry::Notes(notes) => Some(notes),
            Entry::Loaded(_) | Entry::Text(_) | Entry::Pdf(_) | Entry::Link(_) => None,
        }
    }

    pub fn kind(self) -> DocumentKind {
        match self {
            Entry::Loaded(_) => DocumentKind::Workbook,
            Entry::Text(text) => text.kind,
            Entry::Pdf(_) => DocumentKind::Pdf,
            Entry::Notes(_) => DocumentKind::WhatsNew,
            Entry::Link(link) => link.kind,
        }
    }

    pub fn to_link(self) -> Link {
        match self {
            Entry::Loaded(document) => document.to_link(),
            Entry::Text(text) => text.to_link(),
            Entry::Pdf(pdf) => pdf.to_link(),
            Entry::Notes(notes) => notes.to_link(),
            Entry::Link(link) => link.clone(),
        }
    }
}

impl Document {
    pub fn to_link(&self) -> Link {
        Link {
            id: self.id,
            space: self.space,
            untitled: self.untitled(),
            path: self.path.clone(),
            recovery: None,
            dirty: self.dirty,
            read_only: self.read_only,
            unsupported: self.unsupported.clone(),
            copy_lacks: self.copy_lacks.clone(),
            sheet: self.sheet,
            view: self.view,
            size: None,
            status: LinkStatus::NotLoaded,
            recovery_lost: false,
            origin: Some(self.origin),
            kind: DocumentKind::Workbook,
            mode: ViewMode::default(),
            csv: self.settled_csv(),
            base: None,
            pdf: Default::default(),
            text_zoom: Default::default(),
            rested: Some(Box::new(Rested {
                file: self.file_seen(),
                hibernation: None,
                zooms: self.zooms().all(),
                announced: self.announced,
                rules_left_out_told: self.rules_left_out_told,
            })),
        }
    }

    // A restored workbook stands on a recovery copy, whose own stamp says nothing about the
    // file, so the guard it was restored with is what carries on. A copy older than the last save
    // goes with the file before it.
    fn file_seen(&self) -> FileSeen {
        let known = self.file_before_save().or(self.file_guard());
        known.unwrap_or_else(|| {
            FileSeen::from_stamp(self.workbook().and_then(|workbook| workbook.file_stamp()))
        })
    }

    // The link a workbook becomes when it goes to disk with its undo history. With unsaved work
    // its recovery copy holds the same work, and is what loads if the dump cannot be read;
    // a saved workbook has none and falls back to its file.
    pub fn to_hibernated_link(&self, recovery: Option<PathBuf>, dump: PathBuf, kept: Kept) -> Link {
        Link {
            dirty: self.needs_recovery(),
            recovery,
            rested: Some(Box::new(Rested {
                file: self.file_seen(),
                hibernation: Some(Hibernation {
                    dump,
                    kept,
                    restored: self.restored.clone(),
                }),
                zooms: self.zooms().all(),
                announced: self.announced,
                rules_left_out_told: self.rules_left_out_told,
            })),
            ..self.to_link()
        }
    }

    // Work that exists only in memory: unsaved edits, or an untitled workbook that was never saved.
    pub fn needs_recovery(&self) -> bool {
        self.dirty || (self.path.is_none() && !self.is_pristine())
    }

    // Unsaved work whose recovery copy holds all of it, doing nothing right now: if the dump
    // cannot be read back, the copy still has the work.
    pub fn can_hibernate(&self) -> bool {
        self.needs_recovery()
            && self.recovery_is_current()
            && self.has_recovery_copy()
            && self.review.is_empty()
            && !self.has_pending()
            && !self.has_pending_save()
            && self.file_job() == FileJob::Idle
            && !self.hibernation_was_refused()
    }

    // A saved workbook doing nothing right now. It needs no recovery copy: if the dump cannot be
    // read back, its file is loaded instead and only the undo history is lost.
    pub fn can_hibernate_saved(&self) -> bool {
        self.can_unload()
            && self.review.is_empty()
            && !self.has_pending_save()
            && !self.hibernation_was_refused()
    }

    pub fn can_dump(&self) -> bool {
        self.can_hibernate() || self.can_hibernate_saved()
    }

    // A clean workbook with a file to come back from, doing nothing right now.
    pub fn can_unload(&self) -> bool {
        self.path.is_some()
            && !self.needs_recovery()
            && !self.has_pending()
            && self.file_job() == FileJob::Idle
    }
}
