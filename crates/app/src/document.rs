use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime};
use zenkai_i18n::t;

use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{
    Engine, EngineError, FormatEdits, Kept, SaveSnapshot, SaveTarget, Separators, Stamp,
    Unsupported, Workbook, with_large_stack,
};
use zenkai_grid::{GridCell, Layout, ViewState};
use zenkai_types::{
    CellPos, CellStyle, Contents, HAlign, LoggedChange, Range, SheetId, SheetInfo, SheetZoom,
    WorkbookId,
};

use crate::agent_review::{CaughtUp, FollowUp, Review};
use crate::csv_options::{CsvBinding, CsvOptions};
use crate::entry::{FileSeen, display_name};
use crate::files;
use crate::find::FindBar;
use crate::pending_save::{AfterJob, JobEnd, PendingSave};
use crate::sheet_layouts::SheetLayouts;
use crate::sheet_place::{SheetPlace, SheetToShow};
use crate::sheet_tabs::{self, StripTab, UnhideOrigin};
use crate::sheet_zooms::{SheetZooms, WaitingZooms};
use crate::spaces::SpaceId;
use crate::stale_view::{StaleRequest, StaleSlot};

static GENERATION: AtomicU64 = AtomicU64::new(0);

pub type SharedWorkbook = Arc<RwLock<Workbook>>;

pub type Edit = Box<dyn FnOnce(&mut Workbook) -> Result<(), EngineError> + Send>;

// Saves and autosaves write through the same temporary file, so only one runs at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileJob {
    Idle,
    Saving,
    Autosaving,
    // Being written to disk so it can leave memory; nothing else may start meanwhile.
    Hibernating,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReadOnlyRefusal;

// What a save writes and the workbook may not have yet: the zooms and the sheet on screen.
pub struct ChosenInWindow {
    zooms: WaitingZooms,
    sheet: SheetPlace,
}

impl ChosenInWindow {
    // For a job in the background: it waits for whoever is reading the workbook.
    pub fn settle(&self, shared: &RwLock<Workbook>) {
        self.zooms.settle(shared);
        // An edit that ran first may have deleted the sheet, which leaves nothing to select.
        let missed = |workbook: &Workbook| {
            let sheet = self.sheet.now(workbook).ok()?;
            (sheet != workbook.selected_sheet()).then_some(sheet)
        };
        if missed(&read_shared(shared)).is_none() {
            return;
        }
        let mut workbook = shared.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(sheet) = missed(&workbook) {
            workbook.select_sheet(sheet);
        }
    }
}

// What queueing a user edit changes about a document, taken before it so an edit that ends up
// changing nothing can put it back.
#[derive(Clone, Copy, Debug)]
pub struct EditMark {
    dirty: bool,
    edit_count: u64,
    last_edited: Option<Instant>,
    recovery_stale_since: Option<Instant>,
}

// Whether there is a step to undo and one to redo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepsLeft {
    pub undo: bool,
    pub redo: bool,
}

impl StepsLeft {
    fn of(workbook: &Workbook) -> StepsLeft {
        StepsLeft {
            undo: workbook.can_undo(),
            redo: workbook.can_redo(),
        }
    }
}

pub struct Document {
    pub id: WorkbookId,
    pub space: SpaceId,
    untitled: u32,
    workbook: SharedWorkbook,
    stale: Arc<StaleSlot>,
    layouts: SheetLayouts,
    // Not to be read until they have followed the running batch.
    layouts_before_batch: SheetLayouts,
    batch_running: bool,
    // The document before the first user edit still queued, and before those of the last batch
    // with the edit count they left.
    before_queued: Option<EditMark>,
    before_batch: Option<(EditMark, u64)>,
    sheets_stale: bool,
    steps_left: StepsLeft,
    file_job: FileJob,
    pending_save: PendingSave,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub sheet: SheetId,
    pub sheets: Vec<SheetInfo>,
    // One for each of `sheets`: a sheet that takes another place keeps its key.
    sheet_keys: Vec<Option<u32>>,
    zooms: SheetZooms,
    // What the last Unhide commands did, so undoing one goes back to the sheet it left.
    unhidden: Vec<UnhideOrigin>,
    // The tabs the strip draws and their ids, rebuilt only when the sheets change.
    strip: Vec<StripTab>,
    strip_ids: Vec<SheetId>,
    visible_count: usize,
    can_hide: bool,
    has_hidden: bool,
    // The name of the hidden sheet the strip stopped showing when a visible one appeared, for
    // one notice.
    left_hidden: Option<String>,
    // Bumped whenever the sheet list changes, which closes what a dialog chose from the old one.
    sheets_version: u64,
    // What the document's file holds that this workbook may not, for the open notice and a
    // restored session.
    pub unsupported: Vec<Unsupported>,
    // Restored from a recovery copy: what that copy lacks of the file, as no snapshot of the
    // copy can tell it.
    pub restored: Option<Vec<Unsupported>>,
    pub copy_lacks: Option<CopyLacks>,
    pub read_only: bool,
    // Its warnings about `unsupported` and `read_only` were shown, so they are no news when it
    // comes back from rest.
    pub announced: bool,
    // The user knows that some of its conditional formatting is not shown.
    pub rules_left_out_told: bool,
    // Set for every document whose path is a delimited text file: Save writes that file as a
    // CSV, never the workbook as xlsx.
    pub csv: Option<CsvBinding>,
    // Where the file came from; a download keeps agents read-only, as Excel's Protected View.
    pub origin: FileOrigin,
    pending: Vec<Edit>,
    generation: u64,
    edit_count: u64,
    // The edit count the recovery copy on disk was written at.
    autosaved_at: Option<u64>,
    // A zoom is no edit, so the count above does not tell that the copy misses one.
    recovery_misses_zoom: bool,
    sheet_to_show: SheetToShow,
    pub view: ViewState,
    pub find: Option<FindBar>,
    pub review: Review,
    // The review as the running batch left it, for when the batch ends.
    review_followed: Arc<Mutex<Option<FollowUp>>>,
    pub last_used: Instant,
    last_edited: Option<Instant>,
    autosave_attempted: Instant,
    // Since when the recovery copy on disk has missed edits; `None` while it holds them all.
    recovery_stale_since: Option<Instant>,
    // Whether a recovery copy of this session exists on disk for the session file to point at.
    recovery_on_disk: bool,
    // The file that copy was made against, once a save replaced the file and left the copy. Next
    // to the new file's stamp, its older cells would go over the file without a question.
    file_before_save: Option<FileSeen>,
    // Set by an edit; the running autosave drops its write and leaves the old copy in place.
    autosave_cancel: Arc<AtomicBool>,
    // The edit count a hibernation failed at, so the same work is not dumped again and again.
    hibernation_failed_at: Option<u64>,
    // The file as the workbook last had it, kept while the workbook stands on a copy of its
    // work (a dump or a recovery copy) so a Save asks before replacing a file that changed.
    file_guard: Option<FileSeen>,
}

pub fn labels(kinds: &[Unsupported]) -> String {
    let labels: Vec<&str> = kinds.iter().map(|kind| unsupported_label(*kind)).collect();
    labels.join(", ")
}

// The original stays as it was, but a user who deletes it keeps only the copy.
pub fn copy_lacks_notice(lacks: &[Unsupported]) -> Option<String> {
    (!lacks.is_empty()).then(|| t!("notice.copy_lacks", list = labels(lacks)))
}

const MAX_UNKNOWN_FUNCTION_NAMES: usize = 5;

pub fn unknown_functions_notice(names: &[String]) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    let shown = &names[..names.len().min(MAX_UNKNOWN_FUNCTION_NAMES)];
    let mut list = shown.join(", ");
    if names.len() > MAX_UNKNOWN_FUNCTION_NAMES {
        list.push_str(", ...");
    }
    Some(t!("notice.unknown_functions", names = list))
}

pub fn unparsed_formulas_notice(count: usize) -> Option<String> {
    (count > 0).then(|| t!("notice.unparsed_formulas", count = count))
}

pub fn data_tables_notice(count: usize) -> Option<String> {
    (count > 0).then(|| t!("notice.data_tables", count = count))
}

// What a recovery copy lacks of the document's file. It counts only for the copy `written` at
// that time: a crash can leave a newer one than the session knows of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyLacks {
    pub kinds: Vec<Unsupported>,
    pub written: SystemTime,
}

fn add_kinds(kinds: &mut Vec<Unsupported>, more: &[Unsupported]) {
    kinds.extend(more);
    kinds.sort();
    kinds.dedup();
}

fn unsupported_label(unsupported: Unsupported) -> &'static str {
    match unsupported {
        Unsupported::Charts => t!("unsupported.charts"),
        Unsupported::Images => t!("unsupported.images"),
        Unsupported::PivotTables => t!("unsupported.pivot_tables"),
        Unsupported::Macros => t!("unsupported.macros"),
        Unsupported::Comments => t!("unsupported.comments"),
        Unsupported::Tables => t!("unsupported.tables"),
        Unsupported::Hyperlinks => t!("unsupported.hyperlinks"),
        Unsupported::DataValidation => t!("unsupported.data_validation"),
        Unsupported::ExternalLinks => t!("unsupported.external_links"),
        Unsupported::SheetProtection => t!("unsupported.sheet_protection"),
        Unsupported::Outline => t!("unsupported.outline"),
        Unsupported::PageBreaks => t!("unsupported.page_breaks"),
        Unsupported::Sparklines => t!("unsupported.sparklines"),
        Unsupported::ExtendedConditionalFormats => t!("unsupported.extended_conditional_formats"),
        Unsupported::Slicers => t!("unsupported.slicers"),
        Unsupported::CustomViews => t!("unsupported.custom_views"),
        Unsupported::Phonetic => t!("unsupported.phonetic"),
        Unsupported::Scenarios => t!("unsupported.scenarios"),
        Unsupported::CellWatches => t!("unsupported.cell_watches"),
        Unsupported::Connections => t!("unsupported.connections"),
        Unsupported::QueryTables => t!("unsupported.query_tables"),
        Unsupported::CustomXml => t!("unsupported.custom_xml"),
        Unsupported::DataModel => t!("unsupported.data_model"),
        Unsupported::WorkbookProtection => t!("unsupported.workbook_protection"),
        Unsupported::PrinterSettings => t!("unsupported.printer_settings"),
        Unsupported::DamagedFilter => t!("unsupported.damaged_filter"),
        Unsupported::ErrorValues => t!("unsupported.error_values"),
        Unsupported::UnknownExtensions => t!("unsupported.unknown_extensions"),
        Unsupported::ExcessConditionalFormats => t!("unsupported.excess_conditional_formats"),
        Unsupported::FormControls => t!("unsupported.form_controls"),
        Unsupported::EmbeddedObjects => t!("unsupported.embedded_objects"),
        Unsupported::OtherSheetContent => t!("unsupported.other_sheet_content"),
        Unsupported::DialogSheets => t!("unsupported.dialog_sheets"),
    }
}

pub fn with_dirty_marker(name: &str, dirty: bool) -> String {
    let marker = if dirty { "• " } else { "" };
    format!("{marker}{name}")
}

pub fn window_title(name: Option<&str>) -> String {
    name.map_or_else(|| "Zenkai".to_string(), |name| format!("{name} - Zenkai"))
}

impl Document {
    pub fn new(
        id: WorkbookId,
        space: SpaceId,
        untitled: u32,
        mut workbook: Workbook,
        path: Option<PathBuf>,
        unsupported: Vec<Unsupported>,
    ) -> Document {
        // Error flags and month names follow the interface language; a restart applies a new one.
        let language = zenkai_i18n::active().language();
        workbook.set_number_separators(Separators::of(language));
        workbook.set_display_language(language);
        let steps_left = StepsLeft::of(&workbook);
        let sheets = workbook.sheets();
        let sheet_keys = keys_of(&workbook, &sheets);
        let zooms = SheetZooms::read(&workbook);
        let sheet = sheet_tabs::first_shown(&sheets);
        let strip = sheet_tabs::strip(&sheets);
        let strip_ids = strip.iter().map(|tab| tab.id).collect();
        let visible_count = sheet_tabs::visible_count(&sheets);
        let can_hide = sheet_tabs::can_hide_with(visible_count, &sheets, sheet);
        let has_hidden = !sheet_tabs::hidden(&sheets).is_empty();
        let csv = path
            .as_deref()
            .filter(|path| files::opens_as_itself(path))
            .map(|_| CsvBinding::unresolved().with_sheet(workbook.sheet_key(SheetId(0))));
        Document {
            id,
            space,
            untitled,
            workbook: Arc::new(RwLock::new(workbook)),
            stale: Arc::default(),
            layouts: SheetLayouts::default(),
            layouts_before_batch: SheetLayouts::default(),
            batch_running: false,
            before_queued: None,
            before_batch: None,
            sheets_stale: false,
            steps_left,
            file_job: FileJob::Idle,
            pending_save: PendingSave::None,
            path,
            dirty: false,
            sheet,
            sheets,
            sheet_keys,
            zooms,
            unhidden: Vec::new(),
            strip,
            strip_ids,
            visible_count,
            can_hide,
            has_hidden,
            left_hidden: None,
            sheets_version: 0,
            unsupported,
            restored: None,
            copy_lacks: None,
            read_only: false,
            announced: false,
            rules_left_out_told: false,
            csv,
            origin: FileOrigin::Local,
            pending: Vec::new(),
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            edit_count: 0,
            autosaved_at: None,
            recovery_misses_zoom: false,
            sheet_to_show: SheetToShow::default(),
            view: ViewState::default(),
            find: None,
            review: Review::default(),
            review_followed: Arc::default(),
            last_used: Instant::now(),
            last_edited: None,
            autosave_attempted: Instant::now(),
            recovery_stale_since: None,
            recovery_on_disk: false,
            file_before_save: None,
            autosave_cancel: Arc::new(AtomicBool::new(false)),
            hibernation_failed_at: None,
            file_guard: None,
        }
    }

    pub fn name(&self) -> String {
        display_name(self.path.as_deref(), self.untitled)
    }

    pub fn untitled(&self) -> u32 {
        self.untitled
    }

    pub fn name_with_marker(&self) -> String {
        with_dirty_marker(&self.name(), self.dirty)
    }

    // The UI thread never waits: `None` means a recalculation holds the write lock.
    pub fn workbook(&self) -> Option<RwLockReadGuard<'_, Workbook>> {
        read_if_free(&self.workbook)
    }

    // The layout of the sheet on screen. A running batch may have changed the sizes already,
    // so what is built during one is not kept.
    pub fn layout(&mut self) -> Option<Arc<Layout>> {
        let workbook = read_if_free(&self.workbook)?;
        if self.batch_running {
            return Some(Arc::new(Layout::from_sizes(&workbook.sizes(self.sheet))));
        }
        Some(self.layouts.get_or_build(&workbook, self.sheet))
    }

    // For the batch just taken: whoever runs it makes them follow it and gives them back once
    // it has finished. If they never come back, the layouts are built again.
    pub fn take_layouts_before_batch(&mut self) -> SheetLayouts {
        std::mem::take(&mut self.layouts_before_batch)
    }

    pub fn keep_layouts(&mut self, followed: SheetLayouts) {
        self.layouts = followed;
    }

    // Called when a batch of edits ends. `None` when there was nothing to review.
    pub fn finish_review(&mut self) -> Option<CaughtUp> {
        let followed = self
            .review_followed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        Some(self.review.take_followed(followed))
    }

    pub fn sheet_to_show(&self) -> SheetToShow {
        self.sheet_to_show.clone()
    }

    pub fn has_queued_edits(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn stale_slot(&self) -> Arc<StaleSlot> {
        Arc::clone(&self.stale)
    }

    // While a batch holds the write lock: the cells of `ranges` as they were before it, and
    // the part of `ranges` that answer covers. Never a substitute for a live read.
    pub fn stale_cells(
        &self,
        ranges: &[Range],
        formulas: bool,
    ) -> Option<(HashMap<CellPos, GridCell>, Vec<Range>)> {
        self.stale.current()?.cells_in(self.sheet, formulas, ranges)
    }

    pub fn queue_user_edit(&mut self, edit: Edit) -> Result<(), ReadOnlyRefusal> {
        if self.read_only {
            return Err(ReadOnlyRefusal);
        }
        let before = self.edit_mark();
        self.before_queued.get_or_insert(before);
        self.queue(edit);
        self.dirty = true;
        Ok(())
    }

    // A session-only ignore changes no file content, so it marks nothing modified
    // and leaves no recovery trace beyond the workbook itself.
    pub fn queue_transient(&mut self, edit: Edit) -> Result<(), ReadOnlyRefusal> {
        if self.read_only {
            return Err(ReadOnlyRefusal);
        }
        self.pending.push(edit);
        Ok(())
    }

    pub fn edit_mark(&self) -> EditMark {
        EditMark {
            dirty: self.dirty,
            edit_count: self.edit_count,
            last_edited: self.last_edited,
            recovery_stale_since: self.recovery_stale_since,
        }
    }

    // For an edit that wrote nothing: the document is as clean as before it was queued, so
    // the title, the close prompt and autosave do not see a change. Another edit queued
    // meanwhile keeps the mark, and the document stays as the edits left it.
    pub fn forget_unchanged_edit(&mut self, mark: EditMark) -> bool {
        if self.edit_count != mark.edit_count + 1 {
            return false;
        }
        self.restore(mark);
        true
    }

    // For a batch that wrote nothing because every edit in it was refused. An edit queued since
    // keeps the document as it is.
    pub fn forget_refused_batch(&mut self) -> bool {
        let Some((before, left)) = self.before_batch.take() else {
            return false;
        };
        if self.edit_count != left {
            return false;
        }
        self.restore(before);
        true
    }

    // For an edit and the edit that took it back. A recovery copy written in between, or a
    // file job still running, holds the first edit's content, so the document stays marked as
    // edited.
    pub fn forget_edit_taken_back(&mut self, mark: EditMark) -> bool {
        let recovery_holds_it = self.autosaved_at.is_some_and(|at| at > mark.edit_count);
        if self.edit_count != mark.edit_count + 2
            || recovery_holds_it
            || self.file_job != FileJob::Idle
        {
            return false;
        }
        self.restore(mark);
        true
    }

    fn restore(&mut self, mark: EditMark) {
        self.dirty = mark.dirty;
        self.edit_count = mark.edit_count;
        self.last_edited = mark.last_edited;
        self.recovery_stale_since = mark.recovery_stale_since;
    }

    #[cfg(test)]
    pub fn queue_in_test(&mut self, edit: Edit) {
        self.queue(edit);
    }

    // As if the user had paused, which is what an autosave waits for.
    #[cfg(test)]
    pub fn pause_editing_in_test(&mut self) {
        self.last_edited = None;
    }

    fn queue(&mut self, edit: Edit) {
        self.edit_count += 1;
        self.last_edited = Some(Instant::now());
        self.autosave_cancel.store(true, Ordering::Relaxed);
        // Clean work (saved, or a discarded copy) owes no recovery copy, so a stale instant
        // left from before it must not make the first new edit overdue. Callers mark the
        // document dirty after queueing.
        if !self.needs_recovery() {
            self.recovery_stale_since = None;
        }
        self.recovery_stale_since.get_or_insert_with(Instant::now);
        self.pending.push(edit);
    }

    pub fn shared_workbook(&self) -> SharedWorkbook {
        Arc::clone(&self.workbook)
    }

    pub fn workbook_mut(&self) -> Option<RwLockWriteGuard<'_, Workbook>> {
        match self.workbook.try_write() {
            Ok(guard) => Some(guard),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(poisoned)) => {
                tracing::error!("workbook lock poisoned by a failed job; writing it anyway");
                Some(poisoned.into_inner())
            }
        }
    }

    // Read-only jobs (find, save, autosave) share the workbook; they are refused while
    // edits are queued or running so they never describe a document about to change.
    pub fn begin_read(&self) -> Option<SharedWorkbook> {
        (!self.has_pending()).then(|| Arc::clone(&self.workbook))
    }

    pub fn file_job(&self) -> FileJob {
        self.file_job
    }

    pub fn request_save(&mut self) {
        self.pending_save.request();
    }

    // A job of an older generation belongs to a replaced document and settles nothing.
    pub fn settle_save(&mut self, generation: u64, end: JobEnd) -> AfterJob {
        if !self.is_current(generation) {
            return AfterJob::Nothing;
        }
        self.pending_save.settle(end)
    }

    pub fn is_following_up(&self) -> bool {
        self.pending_save.is_following()
    }

    pub fn begin_follow_up(&mut self) -> bool {
        self.pending_save.begin_follow_up()
    }

    pub fn has_pending_save(&self) -> bool {
        self.pending_save != PendingSave::None
    }

    pub fn clear_pending_save(&mut self) {
        self.pending_save.clear();
    }

    pub fn begin_file_job(&mut self, job: FileJob) -> Option<SharedWorkbook> {
        if self.file_job != FileJob::Idle {
            return None;
        }
        let shared = self.begin_read()?;
        self.select_in_engine();
        self.settle_zooms();
        self.file_job = job;
        if job == FileJob::Autosaving {
            self.autosave_cancel = Arc::new(AtomicBool::new(false));
        }
        Some(shared)
    }

    pub fn end_file_job(&mut self, generation: u64) {
        if self.is_current(generation) {
            self.file_job = FileJob::Idle;
        }
    }

    pub fn take_batch(&mut self) -> Option<(SharedWorkbook, Vec<Edit>)> {
        if self.batch_running || (self.pending.is_empty() && !self.review.is_behind()) {
            return None;
        }
        self.batch_running = true;
        self.layouts_before_batch = std::mem::take(&mut self.layouts);
        let mut edits = std::mem::take(&mut self.pending);
        self.before_batch = self
            .before_queued
            .take()
            .map(|before| (before, self.edit_count));
        let waiting = self.zooms.waiting().clone();
        if !waiting.is_empty() {
            // Before the edits, as one of them can copy or delete the sheet of a zoom.
            edits.insert(
                0,
                Box::new(move |workbook| {
                    waiting.give_to(workbook);
                    Ok(())
                }),
            );
        }
        if let Some(review) = self.review.follow_up() {
            let left = Arc::clone(&self.review_followed);
            edits.push(Box::new(move |workbook| {
                let followed = review.catch_up(workbook);
                *left.lock().unwrap_or_else(PoisonError::into_inner) = Some(followed);
                Ok(())
            }));
        }
        Some((Arc::clone(&self.workbook), edits))
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn edit_count(&self) -> u64 {
        self.edit_count
    }

    // `None` for work restored from a previous run, whose edits this run never saw.
    pub fn since_last_edit(&self) -> Option<Duration> {
        self.last_edited.map(|edited| edited.elapsed())
    }

    pub fn since_last_autosave_attempt(&self) -> Duration {
        self.autosave_attempted.elapsed()
    }

    pub fn mark_autosave_attempt(&mut self) {
        self.autosave_attempted = Instant::now();
    }

    pub fn autosave_cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.autosave_cancel)
    }

    pub fn recovery_is_current(&self) -> bool {
        self.autosaved_at == Some(self.edit_count) && !self.recovery_misses_zoom
    }

    pub fn set_autosaved_at(&mut self, edits: Option<u64>) {
        self.autosaved_at = edits;
        self.recovery_misses_zoom = false;
        self.recovery_on_disk = edits.is_some();
        self.file_before_save = None;
    }

    // Before the guard of a file just saved is taken, by a save that leaves the copy in place. A
    // copy that holds all that was written goes with the new file.
    pub fn keep_recovery_copy_through_save(&mut self, edits_written: u64) {
        if self.recovery_on_disk && self.autosaved_at != Some(edits_written) {
            let replaced = self.file_guard.unwrap_or_else(FileSeen::unknown);
            self.file_before_save.get_or_insert(replaced);
        }
    }

    pub fn file_before_save(&self) -> Option<FileSeen> {
        self.file_before_save
    }

    // A save writes everything the copy held, so the copy is obsolete; edits made during the
    // save have none until the next autosave, one interval from now.
    pub fn recovery_superseded_by_save(&mut self) {
        self.set_autosaved_at(None);
        self.recovery_stale_since = self.needs_recovery().then(Instant::now);
        self.mark_autosave_attempt();
    }

    pub fn recovery_written(&mut self, edits: u64) {
        self.set_autosaved_at(Some(edits));
        self.recovery_stale_since = (edits != self.edit_count).then(Instant::now);
    }

    // `copied` are the zooms at the start of the job that wrote the copy.
    pub fn compare_recovery_zooms(&mut self, copied: &[SheetZoom]) {
        self.recovery_misses_zoom = self.zooms.all() != copied;
    }

    pub fn recovery_stale_for(&self) -> Option<Duration> {
        self.recovery_stale_since.map(|since| since.elapsed())
    }

    pub fn has_recovery_copy(&self) -> bool {
        self.recovery_on_disk
    }

    pub fn hibernation_failed(&mut self) {
        self.hibernation_failed_at = Some(self.edit_count);
    }

    pub fn hibernation_was_refused(&self) -> bool {
        self.hibernation_failed_at == Some(self.edit_count)
    }

    pub fn mark_recovery_adopted(&mut self) {
        self.recovery_on_disk = true;
        self.file_before_save = None;
    }

    pub fn is_pristine(&self) -> bool {
        self.path.is_none() && !self.dirty && self.edit_count == 0
    }

    pub fn has_pending(&self) -> bool {
        self.batch_running || !self.pending.is_empty()
    }

    // What the Undo and Redo buttons show. An edit still queued or running is a step to undo.
    pub fn steps_left(&self) -> StepsLeft {
        StepsLeft {
            undo: self.steps_left.undo || self.has_pending(),
            ..self.steps_left
        }
    }

    // Whether an undo, or a redo, would change nothing. Asks the workbook, which a queued or
    // running edit is about to give a step.
    pub fn has_no_step(&self, redo: bool) -> bool {
        !self.has_pending()
            && self
                .workbook()
                .map(|workbook| StepsLeft::of(&workbook))
                .is_some_and(|left| if redo { !left.redo } else { !left.undo })
    }

    // A restored session warns about what the copy lacks before saving over the file. Returns
    // whether the session has to hear of the copy.
    pub fn recovery_lacks(&mut self, lacks: &[Unsupported], written: Option<SystemTime>) -> bool {
        add_kinds(&mut self.unsupported, lacks);
        // The snapshot only knows what was lost since the copy this document came from.
        let mut kinds = self.restored.clone().unwrap_or_default();
        add_kinds(&mut kinds, lacks);
        self.copy_lacks = written.map(|written| CopyLacks { kinds, written });
        !self.unsupported.is_empty()
    }

    pub fn saved_over_file(&mut self, kept: Vec<Unsupported>) {
        self.unsupported = kept;
        self.restored = None;
        self.copy_lacks = None;
        self.file_guard = None;
    }

    pub fn file_guard(&self) -> Option<FileSeen> {
        self.file_guard
    }

    pub fn guard_file(&mut self, seen: FileSeen) {
        self.file_guard = Some(seen);
    }

    // Before a save is tried: the engine answers for every other case once it has run.
    pub fn may_lose_unseen_content(&self) -> bool {
        !self.unseen_losses().is_empty()
    }

    pub fn unseen_losses(&self) -> &[Unsupported] {
        self.restored.as_deref().unwrap_or_default()
    }

    pub fn is_macro_enabled(&self) -> bool {
        self.path
            .as_ref()
            .and_then(|p| p.extension())
            .is_some_and(|e| e.eq_ignore_ascii_case("xlsm"))
    }

    // A job finishing after a document was opened or created meanwhile has an old
    // generation and must not touch the new one.
    pub fn is_current(&self, generation: u64) -> bool {
        generation == self.generation
    }

    pub fn finish_batch(&mut self, generation: u64) -> bool {
        if !self.is_current(generation) {
            return false;
        }
        self.batch_running = false;
        self.stale.clear();
        self.note_format_edits();
        self.sync_sheets();
        true
    }

    // Every edit ends in a batch, so a CSV learns here what it cannot hold changed. The counters
    // only grow, so a batch that cannot read them leaves the binding for the next one that can.
    fn note_format_edits(&mut self) {
        let Some(seen) = self.csv.as_ref().map(|binding| binding.seen_edits) else {
            return;
        };
        let Some((edits, changes)) = self.engine_changes(seen.seq) else {
            return;
        };
        if let Some(binding) = self.csv.as_mut() {
            binding.note(edits, changes);
        }
    }

    // The engine's counters and the changes logged after `seen`; `None` while it is busy.
    fn engine_changes(&self, seen: u64) -> Option<(FormatEdits, Option<Vec<LoggedChange>>)> {
        let read = |workbook: &Workbook| (workbook.format_edits(), workbook.changes_since(seen));
        match self.workbook.try_read() {
            Ok(workbook) => Some(read(&workbook)),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(poisoned)) => Some(read(&poisoned.into_inner())),
        }
    }

    // The document is the CSV file read with these options. What the reading itself did to the
    // workbook is the baseline, so only what the user does after it counts as an edit.
    pub fn bind_csv(&mut self, options: CsvOptions) {
        let sheet = self
            .workbook()
            .and_then(|workbook| workbook.sheet_key(SheetId(0)));
        self.csv = Some(CsvBinding::new(options).with_sheet(sheet));
        self.baseline_csv();
    }

    // The engine's counters now are what the binding has seen.
    pub fn baseline_csv(&mut self) {
        let Some(edits) = self.workbook().map(|workbook| workbook.format_edits()) else {
            return;
        };
        if let Some(binding) = self.csv.as_mut() {
            binding.seen_edits = edits;
        }
    }

    // The binding as a workbook that leaves memory should keep it: up to date with the engine, or
    // with its log lost when the engine cannot be read.
    pub fn settled_csv(&self) -> Option<CsvBinding> {
        let mut binding = self.csv.clone()?;
        match self.engine_changes(binding.seen_edits.seq) {
            Some((edits, changes)) => binding.note(edits, changes),
            None => binding.log.lose(u64::MAX),
        }
        Some(binding)
    }

    pub fn sheets_stale(&self) -> bool {
        self.sheets_stale
    }

    // A busy workbook leaves the sheet list as it was and marks it stale for a retry.
    pub fn sync_sheets(&mut self) {
        let Some((sheets, sheet_keys, last_change, steps_left, zooms)) =
            self.workbook().map(|workbook| {
                let sheets = workbook.sheets();
                let sheet_keys = keys_of(&workbook, &sheets);
                (
                    sheets,
                    sheet_keys,
                    workbook.last_sheet_change(),
                    StepsLeft::of(&workbook),
                    self.zooms.reread(&workbook),
                )
            })
        else {
            self.sheets_stale = true;
            return;
        };
        self.steps_left = steps_left;
        self.sheet_keys = sheet_keys;
        self.sheets_stale = false;
        self.zooms = zooms;
        self.settle_zooms();
        let last = u32::try_from(sheets.len().saturating_sub(1)).unwrap_or(0);
        let before = self.sheet;
        self.sheet = sheet_tabs::settled_active(
            &self.sheets,
            &sheets,
            SheetId(self.sheet.0.min(last)),
            last_change,
            &self.unhidden,
        );
        let changed = self.sheets != sheets;
        if changed {
            let strip = sheet_tabs::strip(&sheets);
            self.left_hidden = sheet_tabs::hidden_sheet_left(&self.strip, &sheets, &strip);
            self.strip_ids = strip.iter().map(|tab| tab.id).collect();
            self.strip = strip;
            self.visible_count = sheet_tabs::visible_count(&sheets);
            self.can_hide = sheet_tabs::can_hide_with(self.visible_count, &sheets, self.sheet);
            self.has_hidden = !sheet_tabs::hidden(&sheets).is_empty();
            self.sheets = sheets;
            self.sheets_version += 1;
        }
        if changed || self.sheet != before {
            self.select_in_engine();
        }
    }

    pub fn show_selected_sheet(&mut self) {
        let selected = self.workbook().map(|workbook| workbook.selected_sheet());
        if let Some(sheet) = selected.filter(|sheet| self.is_shown(*sheet)) {
            self.sheet = sheet;
        }
    }

    // What a save writes as the active tab is the sheet the user is on. A busy workbook misses
    // it until the save itself, which settles what `chosen_in_window` gives.
    pub fn select_in_engine(&self) {
        if let Some(mut workbook) = self.workbook_mut() {
            workbook.select_sheet(self.sheet);
        }
    }

    // The zoom of the sheet on screen.
    pub fn zoom(&self) -> SheetZoom {
        self.zooms.of(self.sheet)
    }

    pub fn zooms(&self) -> &SheetZooms {
        &self.zooms
    }

    // A zoom alone does not mark the document as modified, so closing never asks because of it;
    // the next save for any other reason writes it. Setting `dirty` here would change that.
    pub fn set_zoom(&mut self, zoom: SheetZoom) {
        self.zooms.set(self.sheet, zoom);
        self.recovery_misses_zoom = true;
        self.settle_zooms();
    }

    // For a job that writes the workbook, which may start while another one is reading it.
    pub fn chosen_in_window(&self) -> ChosenInWindow {
        ChosenInWindow {
            zooms: self.zooms.waiting().clone(),
            sheet: self.place_of(self.sheet),
        }
    }

    fn settle_zooms(&self) {
        let waiting = self.zooms.waiting();
        if !waiting.is_empty()
            && let Some(mut workbook) = self.workbook_mut()
        {
            waiting.give_to(&mut workbook);
        }
    }

    pub fn strip(&self) -> &[StripTab] {
        &self.strip
    }

    pub fn strip_ids(&self) -> &[SheetId] {
        &self.strip_ids
    }

    pub fn take_left_hidden(&mut self) -> Option<String> {
        self.left_hidden.take()
    }

    pub fn has_hidden_sheets(&self) -> bool {
        self.has_hidden
    }

    pub fn can_hide(&self) -> bool {
        self.can_hide
    }

    pub fn sheets_version(&self) -> u64 {
        self.sheets_version
    }

    // Whether the strip lists the sheet, so it can be the active one.
    pub fn is_shown(&self, sheet: SheetId) -> bool {
        self.strip_ids.binary_search(&sheet).is_ok()
    }

    pub fn note_unhide(&mut self, sheets: Vec<SheetId>) {
        let origin = UnhideOrigin {
            sheets,
            active_before: self.sheet,
        };
        sheet_tabs::remember(&mut self.unhidden, origin);
    }

    pub fn shown_sheet_key(&self) -> Option<u32> {
        self.sheet_key(self.sheet)
    }

    fn sheet_key(&self, sheet: SheetId) -> Option<u32> {
        *self.sheet_keys.get(sheet.0 as usize)?
    }

    // For an edit of `sheet`, which can run after others that change the places.
    pub fn place_of(&self, sheet: SheetId) -> SheetPlace {
        SheetPlace::new(sheet, self.sheet_key(sheet))
    }

    // None when that sheet is gone.
    pub fn sheet_at(&self, place: SheetPlace) -> Option<SheetId> {
        place.among(&self.sheets, |sheet| self.sheet_key(sheet))
    }

    // False when the sheet of that key is gone or hidden, and then the sheet shown is as it was.
    pub fn stay_on_sheet(&mut self, key: u32) -> bool {
        let has_key = |sheet: &SheetId| self.sheet_keys.get(sheet.0 as usize) == Some(&Some(key));
        // The sheet shown goes first: a malformed file can give two sheets the same key.
        let found = std::iter::once(self.sheet)
            .filter(|sheet| self.strip_ids.contains(sheet))
            .chain(self.strip_ids.iter().copied())
            .find(has_key);
        let Some(sheet) = found else {
            return false;
        };
        if self.sheet != sheet {
            self.sheet = sheet;
            self.select_in_engine();
        }
        true
    }

    // The sheet after an edit that named one: it may be a sheet the strip does not list.
    pub fn keep_sheet_shown(&mut self) {
        if let Some(nearest) = sheet_tabs::nearest(&self.strip_ids, self.sheet) {
            self.sheet = nearest;
        }
    }

    // With `formulas`, cells holding a formula show it instead of its value (Ctrl+`).
    pub fn cells(&self, ranges: &[Range], formulas: bool) -> Option<HashMap<CellPos, GridCell>> {
        let workbook = self.workbook()?;
        let mut unread = None;
        let (book, sheet): (&Workbook, _) = (&workbook, self.sheet);
        let mut cells = if formulas {
            let noted = &mut unread;
            with_large_stack(move || read_cells_noting(book, sheet, ranges, formulas, noted))
        } else {
            read_cells_noting(book, sheet, ranges, formulas, &mut unread)
        };
        add_formatted_blanks(&workbook, self.sheet, ranges, &mut cells, &mut unread);
        note_unread_styles(self.sheet, unread);
        Some(cells)
    }
}

fn keys_of(workbook: &Workbook, sheets: &[SheetInfo]) -> Vec<Option<u32>> {
    sheets
        .iter()
        .map(|sheet| workbook.sheet_key(sheet.id))
        .collect()
}

// The first style the engine could not read in one refresh, logged once per sheet and
// refresh instead of once per cell.
fn note_unread_styles(sheet: SheetId, unread: Option<EngineError>) {
    if let Some(error) = unread {
        tracing::warn!(%error, sheet = sheet.0, "styles unread; showing the cells without them");
    }
}

pub fn read_cells(
    workbook: &Workbook,
    sheet: SheetId,
    ranges: &[Range],
    formulas: bool,
) -> HashMap<CellPos, GridCell> {
    let mut unread = None;
    let cells = read_cells_noting(workbook, sheet, ranges, formulas, &mut unread);
    note_unread_styles(sheet, unread);
    cells
}

fn read_cells_noting(
    workbook: &Workbook,
    sheet: SheetId,
    ranges: &[Range],
    formulas: bool,
    unread: &mut Option<EngineError>,
) -> HashMap<CellPos, GridCell> {
    let end = workbook.used_end(sheet);
    let limit = CellPos::new(end.row.offset(1), end.col.offset(1));
    let clipped: Vec<Range> = ranges
        .iter()
        .filter_map(|range| range.clip_to(limit))
        .collect();
    clipped
        .iter()
        .flat_map(Range::positions)
        .filter_map(|pos| {
            Some((
                pos,
                read_cell_noting(workbook, sheet, pos, formulas, unread)?,
            ))
        })
        .collect()
}

// A column, a row or a rule over them formats the blank cells past the used range too, and
// `read_cells` stops one row and column past it. Only the cells of the ranges asked for are
// asked, so the work follows what is on screen.
fn add_formatted_blanks(
    workbook: &Workbook,
    sheet: SheetId,
    ranges: &[Range],
    cells: &mut HashMap<CellPos, GridCell>,
    unread: &mut Option<EngineError>,
) {
    let end = workbook.used_end(sheet);
    let limit = CellPos::new(end.row.offset(1), end.col.offset(1));
    let beyond: Vec<CellPos> = ranges
        .iter()
        .flat_map(Range::positions)
        .filter(|pos| pos.row > limit.row || pos.col > limit.col)
        .collect();
    let mut show = |pos, style| {
        if draws_nothing(&style) {
            cells.remove(&pos);
        } else {
            let blank = GridCell {
                text: "".into(),
                kind: zenkai_types::ValueKind::Empty,
                style,
                number_as_text: false,
            };
            cells.insert(pos, blank);
        }
    };
    match workbook.line_styles(sheet, &beyond) {
        Ok(styles) => styles.into_iter().for_each(|(pos, style)| show(pos, style)),
        Err(error) => {
            unread.get_or_insert(error);
        }
    }
    for pos in beyond {
        match workbook.rule_style(sheet, pos) {
            Ok(Some(style)) => show(pos, style),
            Ok(None) => {}
            Err(error) => {
                unread.get_or_insert(error);
            }
        }
    }
}

fn draws_nothing(style: &CellStyle) -> bool {
    style.fill.is_none()
        && !style.border_top
        && !style.border_left
        && !style.border_bottom
        && !style.border_right
        && style.align != HAlign::CenterContinuous
}

// `None` for a cell the grid draws nothing for. A blank cell with Center Across Selection
// is kept: a run's text can cross it, and run building reads it from the cache.
pub fn read_cell(
    workbook: &Workbook,
    sheet: SheetId,
    pos: CellPos,
    formulas: bool,
) -> Option<GridCell> {
    let mut unread = None;
    let cell = read_cell_noting(workbook, sheet, pos, formulas, &mut unread);
    note_unread_styles(sheet, unread);
    cell
}

fn read_cell_noting(
    workbook: &Workbook,
    sheet: SheetId,
    pos: CellPos,
    formulas: bool,
    unread: &mut Option<EngineError>,
) -> Option<GridCell> {
    let view = workbook.cell(sheet, pos);
    let shown = match workbook.rule_style(sheet, pos) {
        Ok(Some(shown)) => shown,
        Ok(None) => view.style,
        Err(error) => {
            unread.get_or_insert(error);
            view.style
        }
    };
    if view.text.is_empty() && draws_nothing(&shown) {
        return None;
    }
    let formula = formulas
        .then(|| workbook.input(sheet, pos))
        .filter(|input| input.starts_with('='));
    let number_as_text = formula.is_none() && workbook.number_text_flag(sheet, pos);
    Some(match formula {
        Some(formula) => GridCell {
            text: formula.into(),
            kind: zenkai_types::ValueKind::Text,
            style: shown,
            number_as_text: false,
        },
        None => GridCell {
            text: view.text.into(),
            kind: view.kind,
            style: shown,
            number_as_text,
        },
    })
}

pub fn contents_of(
    workbook: &Workbook,
    sheet: SheetId,
) -> Option<impl Fn(CellPos) -> Contents + Sync + '_> {
    workbook
        .contents(sheet)
        .inspect_err(|error| tracing::error!(%error, "could not read the sheet contents"))
        .ok()
}

fn read_if_free(shared: &RwLock<Workbook>) -> Option<RwLockReadGuard<'_, Workbook>> {
    match shared.try_read() {
        Ok(guard) => Some(guard),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Poisoned(poisoned)) => {
            tracing::error!("workbook lock poisoned by a failed job; reading it anyway");
            Some(poisoned.into_inner())
        }
    }
}

pub fn read_shared(shared: &RwLock<Workbook>) -> RwLockReadGuard<'_, Workbook> {
    shared.read().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangedFile {
    // A save stops when the file it would replace cannot be copied from, so the user decides.
    Ask,
    Replace,
}

// A gone base cannot be the target still there, so it is only written over when a guard
// vouched for the target: without one nothing has checked that file.
fn retries_whole(
    error: &EngineError,
    target: &Path,
    changed: ChangedFile,
    guard: Option<FileSeen>,
) -> bool {
    match error {
        EngineError::ChangedOnDisk(base) | EngineError::BaseUnusable { path: base, .. } => {
            changed == ChangedFile::Replace
                || matches!(target.try_exists(), Ok(false))
                || (guard.is_some() && matches!(base.try_exists(), Ok(false)))
                || !files::same_file(base, target, files::Unresolved::AssumeSame)
        }
        _ => false,
    }
}

// The read lock is held only while the snapshot is taken, which fingerprints every sheet and
// copies the ones the save writes: writing and verifying it takes far longer, and an edit
// waiting for the write lock blocks every reader meanwhile.
fn with_snapshot<T: std::fmt::Debug>(
    shared: &RwLock<Workbook>,
    job: FileJob,
    target: &Path,
    kind: SaveTarget,
    changed: ChangedFile,
    guard: Option<FileSeen>,
    attempt: impl Fn(SaveSnapshot) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    let started = Instant::now();
    let snapshot = read_shared(shared).save_snapshot(target, kind);
    let locked_ms = started.elapsed().as_millis();
    let mut first = snapshot.and_then(&attempt);
    // An ordinary edit can leave rows that cannot be copied, one sheet found on each attempt
    // and written whole by the next. A renamed, new or moved sheet the file cannot take is one
    // more attempt, which writes everything.
    let mut sheets_left = None;
    while let Err(
        error @ (EngineError::RowsNotCopied { .. } | EngineError::SheetListNotCopied { .. }),
    ) = &first
    {
        let left = sheets_left.unwrap_or_else(|| read_shared(shared).sheets().len() + 1);
        if left == 0 {
            break;
        }
        sheets_left = Some(left - 1);
        tracing::info!(?job, %error, "saving again without that copy");
        // The engine looks again at the file it copies from, which is not always the target.
        first = if changed == ChangedFile::Ask && file_changed_since(guard, target) {
            Err(EngineError::ChangedOnDisk(target.to_path_buf()))
        } else {
            read_shared(shared)
                .save_snapshot(target, kind)
                .and_then(&attempt)
        };
    }
    let retry = first
        .as_ref()
        .err()
        .is_some_and(|error| retries_whole(error, target, changed, guard));
    // The engine forgot the file it copies from, so this snapshot writes everything.
    let finished = match (retry, first) {
        (true, Err(error)) => {
            tracing::warn!(?job, %error, "the file copied from changed, writing it whole");
            read_shared(shared)
                .save_snapshot(target, kind)
                .map(|snapshot| match changed {
                    ChangedFile::Replace => snapshot.replacing_changed_file(),
                    ChangedFile::Ask => snapshot,
                })
                .and_then(&attempt)
        }
        (_, first) => first,
    };
    let total_ms = started.elapsed().as_millis();
    match &finished {
        Ok(outcome) => tracing::info!(?job, ?outcome, locked_ms, total_ms, "workbook save ended"),
        Err(error) => {
            tracing::warn!(?job, %error, locked_ms, total_ms, "writing the workbook failed")
        }
    }
    finished
}

// Returns what the written copy lacks of the document's own file.
pub fn write_snapshot(
    shared: &RwLock<Workbook>,
    job: FileJob,
    target: &Path,
    kind: SaveTarget,
    write: impl Fn(SaveSnapshot) -> Result<(), EngineError>,
) -> Result<Vec<Unsupported>, EngineError> {
    with_snapshot(
        shared,
        job,
        target,
        kind,
        ChangedFile::Replace,
        None,
        |snapshot| {
            let lacks = snapshot.dropped().to_vec();
            write(snapshot).map(|()| lacks)
        },
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotOutcome {
    Written { lacks: Vec<Unsupported> },
    Abandoned,
}

// The snapshot is taken regardless, but once the edit that cancelled it is known the write
// never starts: the writer only renames a finished temp file over the target, so the copy
// already on disk stays whole and the next idle retries.
pub fn write_snapshot_unless(
    shared: &RwLock<Workbook>,
    job: FileJob,
    target: &Path,
    kind: SaveTarget,
    cancelled: &AtomicBool,
    write: impl Fn(SaveSnapshot) -> Result<(), EngineError>,
) -> Result<SnapshotOutcome, EngineError> {
    with_snapshot(
        shared,
        job,
        target,
        kind,
        ChangedFile::Replace,
        None,
        |snapshot| {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(SnapshotOutcome::Abandoned);
            }
            let lacks = snapshot.dropped().to_vec();
            write(snapshot).map(|()| SnapshotOutcome::Written { lacks })
        },
    )
}

// Writes the workbook and its history to `dump`; the workbook stays where it is.
pub fn write_hibernation(shared: &RwLock<Workbook>, dump: &Path) -> Result<Kept, EngineError> {
    let started = Instant::now();
    let kept = read_shared(shared).hibernate(dump);
    let elapsed_ms = started.elapsed().as_millis();
    match &kept {
        Ok(_) => tracing::info!(?dump, elapsed_ms, "workbook hibernated"),
        Err(error) => tracing::warn!(?dump, %error, elapsed_ms, "could not hibernate a workbook"),
    }
    kept
}

fn allows(accepted: &[Unsupported], dropped: &[Unsupported]) -> bool {
    dropped.iter().all(|kind| accepted.contains(kind))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentSave {
    Written { kept: Vec<Unsupported> },
    Refused { dropped: Vec<Unsupported> },
    // Nothing was written: the file to replace changed on disk or cannot be copied from.
    BaseChanged,
}

// A file that is gone is not a change: saving recreates it. Without a guard nothing was seen.
pub fn file_changed_since(guard: Option<FileSeen>, target: &Path) -> bool {
    guard.is_some_and(|seen| match Stamp::of(target) {
        Ok(now) => seen.changed(now),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    })
}

// Checked on every attempt: a retry writes the whole file and may drop more than the first.
pub fn save_document_file(
    shared: &RwLock<Workbook>,
    target: &Path,
    accepted: &[Unsupported],
    changed: ChangedFile,
    guard: Option<FileSeen>,
    write: impl Fn(SaveSnapshot) -> Result<(), EngineError>,
) -> Result<DocumentSave, EngineError> {
    // A workbook that came back from a copy of its work does not hold the file it was opened
    // from, so the engine cannot tell the file changed; the stamp taken at rest can.
    if changed == ChangedFile::Ask && file_changed_since(guard, target) {
        return Ok(DocumentSave::BaseChanged);
    }
    let saved = with_snapshot(
        shared,
        FileJob::Saving,
        target,
        SaveTarget::Document,
        changed,
        guard,
        |snapshot| {
            if !allows(accepted, snapshot.dropped()) {
                return Ok(DocumentSave::Refused {
                    dropped: snapshot.dropped().to_vec(),
                });
            }
            let kept = snapshot.kept().to_vec();
            write(snapshot).map(|()| DocumentSave::Written { kept })
        },
    );
    match saved {
        Err(EngineError::BaseUnusable { .. } | EngineError::ChangedOnDisk(_))
            if changed == ChangedFile::Ask =>
        {
            Ok(DocumentSave::BaseChanged)
        }
        other => other,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct CopyWritten {
    // What the written file holds that Zenkai does not show.
    pub kept: Vec<Unsupported>,
    // What the original file holds that the written one does not.
    pub lacks: Vec<Unsupported>,
}

// For a file Save As gave a name of its own: the original is never written.
pub fn write_document_copy(
    shared: &RwLock<Workbook>,
    target: &Path,
    write: impl Fn(SaveSnapshot) -> Result<(), EngineError>,
) -> Result<CopyWritten, EngineError> {
    with_snapshot(
        shared,
        FileJob::Saving,
        target,
        SaveTarget::Document,
        ChangedFile::Replace,
        None,
        |snapshot| {
            let copy = CopyWritten {
                kept: snapshot.kept().to_vec(),
                lacks: snapshot.dropped().to_vec(),
            };
            write(snapshot).map(|()| copy)
        },
    )
}

// What a save of another kind of file at `target` would drop, and what the workbook has `unseen`
// of its own file.
pub fn losses_of_copy(
    shared: &RwLock<Workbook>,
    target: &Path,
    unseen: Vec<Unsupported>,
) -> Result<Vec<Unsupported>, EngineError> {
    let snapshot = read_shared(shared).save_snapshot(target, SaveTarget::Document)?;
    let mut lost = unseen;
    add_kinds(&mut lost, snapshot.dropped());
    Ok(lost)
}

// What every edit that writes something changes: it leaves an undo step or logs a change.
#[derive(PartialEq, Eq)]
pub struct EditTrace {
    undo_depth: usize,
    changes: FormatEdits,
}

impl EditTrace {
    pub fn of(workbook: &Workbook) -> EditTrace {
        EditTrace {
            undo_depth: workbook.undo_depth(),
            changes: workbook.format_edits(),
        }
    }

    // `errors` are those of a batch of `count` edits run since.
    pub fn nothing_written(
        &self,
        workbook: &Workbook,
        count: usize,
        errors: &[EngineError],
    ) -> bool {
        // An engine that stopped halfway answers with this error, and can have written with no trace.
        let stopped = errors
            .iter()
            .any(|error| matches!(error, EngineError::InvalidFile(_)));
        !stopped && errors.len() == count && *self == EditTrace::of(workbook)
    }
}

// The engine recalculates in place and cannot yield, so the write lock is held for the whole
// batch. The grid's reads meanwhile come from a copy of its surroundings taken just before.
pub fn run_batch_serving(
    shared: &RwLock<Workbook>,
    edits: Vec<Edit>,
    stale: Option<StaleRequest>,
) -> Vec<EngineError> {
    if let Some(request) = &stale
        && request.slot.last_batch_was_slow()
    {
        request.publish_from(&read_shared(shared), request.slot.copy_time());
    }
    let waited = Instant::now();
    let mut guard = shared.write().unwrap_or_else(PoisonError::into_inner);
    let started = Instant::now();
    let workbook: &mut Workbook = &mut guard;
    let count = edits.len();
    let run = zenkai_engine::run_with_engine_stack(|| {
        let errors = edits
            .into_iter()
            .filter_map(|edit| {
                workbook.start_edit();
                edit(workbook).err()
            })
            .collect::<Vec<_>>();
        workbook.warm_used_areas();
        Ok(errors)
    });
    let errors = run.unwrap_or_else(|error| vec![error]);
    if let Some(request) = &stale {
        request.slot.record_hold(started.elapsed());
    }
    let (waited_ms, ran_ms) = (
        started.duration_since(waited).as_millis(),
        started.elapsed().as_millis(),
    );
    match errors.first() {
        None => tracing::info!(count, waited_ms, ran_ms, "edit batch done"),
        Some(error) => {
            tracing::warn!(count, waited_ms, ran_ms, failed = errors.len(), %error, "edit batch had errors")
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenkai_engine::HighlightRule;
    use zenkai_types::RowIdx;

    #[test]
    fn a_layout_is_never_kept_across_a_batch_it_did_not_follow() {
        let workbook = Workbook::new_empty().unwrap();
        let mut document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
        let first_row = |document: &mut Document| {
            let layout = document.layout().unwrap();
            layout.row_height(RowIdx::default())
        };
        let resize = |document: &mut Document, pixels: f32| {
            document.queue_in_test(Box::new(move |book| {
                book.set_row_height(SheetId(0), RowIdx::default(), pixels)
            }));
        };
        first_row(&mut document);

        resize(&mut document, 50.0);
        let (shared, edits) = document.take_batch().unwrap();
        first_row(&mut document);
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        assert_eq!(first_row(&mut document), 50.0);
        assert!(document.finish_batch(document.generation()));
        assert_eq!(first_row(&mut document), 50.0);

        resize(&mut document, 70.0);
        let (shared, edits) = document.take_batch().unwrap();
        let mut layouts = document.take_layouts_before_batch();
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        layouts.follow(&read_shared(&shared));
        assert!(document.finish_batch(document.generation()));
        document.keep_layouts(layouts);
        assert_eq!(first_row(&mut document), 70.0);
    }

    #[test]
    fn formula_view_shows_formulas_and_keeps_values() {
        use zenkai_engine::Engine;
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = vec![vec!["2".to_string(), "=A1*3".to_string()]];
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
        let range = Range::parse_a1("A1:B1").unwrap();
        let b1 = CellPos::parse_a1("B1").unwrap();
        assert_eq!(
            document.cells(&[range], false).unwrap()[&b1].text.as_ref(),
            "6"
        );
        let formulas = document.cells(&[range], true).unwrap();
        assert_eq!(formulas[&b1].text.as_ref(), "=A1*3");
        assert_eq!(formulas[&CellPos::default()].text.as_ref(), "2");
    }

    fn with_rule(values: &[&str], rule: HighlightRule, selection: Range) -> Document {
        use zenkai_engine::{Engine, Preset};
        let mut workbook = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
        workbook
            .set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        workbook
            .add_highlight_rule(
                SheetId(0),
                &[selection],
                &rule,
                Preset::LightRedFillDarkRedText,
                || false,
            )
            .unwrap();
        Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new())
    }

    const RULE_FILL: Option<zenkai_types::Rgb> = Some(zenkai_types::Rgb(0xFF_C7_CE));

    #[test]
    fn cells_show_the_format_their_rule_gives_and_the_others_their_own() {
        let selection = Range::parse_a1("A1:A3").unwrap();
        let document = with_rule(
            &["1", "9", "20"],
            HighlightRule::GreaterThan("5".into()),
            selection,
        );
        let cells = document.cells(&[selection], false).unwrap();
        let at = |a1: &str| &cells[&CellPos::parse_a1(a1).unwrap()];
        assert_eq!(at("A1").style.fill, None);
        assert_eq!(at("A2").style.fill, RULE_FILL);
        assert_eq!(at("A3").style.fill, RULE_FILL);
    }

    #[test]
    fn a_rule_over_a_whole_column_formats_the_blanks_below_the_used_range() {
        let whole_column = Range::new(CellPos::default(), CellPos::parse_a1("A1048576").unwrap());
        let document = with_rule(
            &["20", "1"],
            HighlightRule::LessThan("10".into()),
            whole_column,
        );
        let viewport = Range::parse_a1("A1:A12").unwrap();
        let cells = document.cells(&[viewport], false).unwrap();
        let blank = &cells[&CellPos::parse_a1("A12").unwrap()];
        assert!(blank.text.is_empty());
        assert_eq!(blank.style.fill, RULE_FILL);
        assert_eq!(cells[&CellPos::parse_a1("A1").unwrap()].style.fill, None);
    }

    const LINE_FILL: zenkai_types::Rgb = zenkai_types::Rgb(0xFF_FF_00);

    fn filled_lines(lines: &[&str]) -> Workbook {
        let mut workbook = Workbook::new_empty().unwrap();
        for a1 in ["A1", "A2"] {
            workbook
                .set_input(SheetId(0), CellPos::parse_a1(a1).unwrap(), "x")
                .unwrap();
        }
        for line in lines {
            let change = zenkai_types::StyleChange::Fill(Some(LINE_FILL));
            workbook
                .apply_style(SheetId(0), Range::parse_a1(line).unwrap(), change)
                .unwrap();
        }
        workbook
    }

    fn fills(workbook: Workbook, viewport: &str) -> HashMap<String, zenkai_types::Rgb> {
        let document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
        document
            .cells(&[Range::parse_a1(viewport).unwrap()], false)
            .unwrap()
            .into_iter()
            .filter_map(|(pos, cell)| Some((pos.to_string(), cell.style.fill?)))
            .collect()
    }

    #[test]
    fn a_filled_column_or_row_shows_its_fill_past_the_used_cells() {
        let filled = fills(filled_lines(&["E1:E1048576"]), "A1:G30");
        assert_eq!(filled.len(), 30, "{filled:?}");
        assert!((1..=30).all(|row| filled.get(&format!("E{row}")) == Some(&LINE_FILL)));

        let filled = fills(filled_lines(&["A9:XFD9"]), "A1:G30");
        assert_eq!(filled.len(), 7, "{filled:?}");
        assert!(('A'..='G').all(|col| filled.get(&format!("{col}9")) == Some(&LINE_FILL)));
    }

    #[test]
    fn a_rule_wins_over_the_fill_of_its_column_past_the_used_cells() {
        use zenkai_engine::Preset;
        let mut workbook = filled_lines(&["E1:E1048576"]);
        workbook
            .add_highlight_rule(
                SheetId(0),
                &[Range::parse_a1("E20:E1048576").unwrap()],
                &HighlightRule::LessThan("10".into()),
                Preset::LightRedFillDarkRedText,
                || false,
            )
            .unwrap();
        let filled = fills(workbook, "D18:F22");
        assert_eq!(filled.len(), 5, "{filled:?}");
        assert_eq!(filled["E19"], LINE_FILL);
        assert_eq!(Some(filled["E20"]), RULE_FILL);
    }

    #[test]
    fn blank_cells_no_rule_formats_stay_out_of_the_cache() {
        let selection = Range::parse_a1("A1:A2").unwrap();
        let document = with_rule(
            &["1", "9"],
            HighlightRule::GreaterThan("5".into()),
            selection,
        );
        let cells = document
            .cells(&[Range::parse_a1("A1:C20").unwrap()], false)
            .unwrap();
        assert!(!cells.contains_key(&CellPos::parse_a1("C20").unwrap()));
        assert!(!cells.contains_key(&CellPos::parse_a1("A10").unwrap()));
    }

    fn document() -> Document {
        Document::new(
            WorkbookId(0),
            SpaceId(0),
            1,
            Workbook::new_empty().unwrap(),
            None,
            Vec::new(),
        )
    }

    fn noop() -> Edit {
        Box::new(|_| Ok(()))
    }

    #[test]
    fn a_stale_job_settles_nothing_in_a_new_document() {
        let old = document();
        let generation = old.generation();
        let mut current = document();
        current.request_save();
        assert_eq!(
            current.settle_save(generation, JobEnd::Autosaved),
            AfterJob::Nothing
        );
        let own = current.generation();
        assert_eq!(
            current.settle_save(own, JobEnd::Autosaved),
            AfterJob::SaveAgain
        );
    }

    #[test]
    fn a_read_only_document_refuses_user_edits_and_stays_clean() {
        let mut document = document();
        document.read_only = true;
        assert_eq!(document.queue_user_edit(noop()), Err(ReadOnlyRefusal));
        assert!(!document.dirty);
        assert!(document.take_batch().is_none());
    }

    #[test]
    fn an_edit_that_wrote_nothing_leaves_a_clean_document_clean() {
        let mut document = document();
        let mark = document.edit_mark();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert!(document.dirty);
        assert!(document.forget_unchanged_edit(mark));
        assert!(!document.dirty);
        assert!(document.is_pristine());
        assert_eq!(document.edit_count(), 0);
        assert!(document.since_last_edit().is_none());
        assert!(document.recovery_stale_for().is_none());
    }

    #[test]
    fn an_edit_that_wrote_nothing_leaves_a_dirty_document_dirty() {
        let mut document = document();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        let mark = document.edit_mark();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert!(document.forget_unchanged_edit(mark));
        assert!(document.dirty);
        assert_eq!(document.edit_count(), 1);
    }

    #[test]
    fn an_edit_queued_after_the_one_that_wrote_nothing_keeps_the_document_dirty() {
        let mut document = document();
        let mark = document.edit_mark();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert!(!document.forget_unchanged_edit(mark));
        assert!(document.dirty);
        assert_eq!(document.edit_count(), 2);
    }

    #[test]
    fn an_edit_taken_back_leaves_a_clean_document_clean() {
        let mut document = document();
        let mark = document.edit_mark();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert!(document.forget_edit_taken_back(mark));
        assert!(!document.dirty);
        assert_eq!(document.edit_count(), 0);
    }

    #[test]
    fn an_edit_taken_back_is_kept_when_another_edit_came_after() {
        let mut document = document();
        let mark = document.edit_mark();
        for _ in 0..3 {
            assert_eq!(document.queue_user_edit(noop()), Ok(()));
        }
        assert!(!document.forget_edit_taken_back(mark));
        assert_eq!(document.edit_count(), 3);
    }

    #[test]
    fn an_edit_taken_back_is_kept_when_a_recovery_copy_holds_it() {
        let mut document = document();
        let mark = document.edit_mark();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        document.set_autosaved_at(Some(document.edit_count()));
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert!(!document.forget_edit_taken_back(mark));
        assert!(document.dirty);
        assert_eq!(document.edit_count(), 2);
    }

    #[test]
    fn an_edit_taken_back_is_kept_while_a_file_job_runs() {
        let mut document = document();
        let mark = document.edit_mark();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        let _batch = document.take_batch();
        document.finish_batch(document.generation());
        assert!(document.begin_file_job(FileJob::Saving).is_some());
        assert!(!document.forget_edit_taken_back(mark));
        assert!(document.dirty);
    }

    #[test]
    fn an_editable_document_queues_user_edits_and_turns_dirty() {
        let mut document = document();
        assert_eq!(document.queue_user_edit(noop()), Ok(()));
        assert!(document.dirty);
        assert!(document.take_batch().is_some());
    }

    #[test]
    fn a_transient_edit_queues_without_marking_the_document() {
        let mut document = document();
        assert_eq!(document.queue_transient(noop()), Ok(()));
        assert!(!document.dirty);
        assert_eq!(document.edit_count(), 0);
        assert!(document.has_pending());
        document.read_only = true;
        assert_eq!(document.queue_transient(noop()), Err(ReadOnlyRefusal));
    }

    #[test]
    fn stale_job_is_not_current_in_a_new_document() {
        let old = document();
        let generation = old.generation();
        let mut current = document();
        assert!(!current.is_current(generation));
        assert!(!current.finish_batch(generation));
    }

    #[test]
    fn a_busy_workbook_marks_the_sheet_list_stale_until_it_is_synced() {
        let mut document = document();
        document.queue(noop());
        let generation = document.generation();
        let (shared, _) = document.take_batch().unwrap();
        let guard = shared.write().unwrap();
        assert!(document.finish_batch(generation));
        assert!(document.sheets_stale());
        drop(guard);
        document.sync_sheets();
        assert!(!document.sheets_stale());
    }

    // Chooses 70 % for the first of two sheets while a job reads the workbook, then runs `edit`.
    fn edited_after_a_zoom_that_waits(edit: Edit) -> Document {
        use zenkai_engine::Engine;
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        let mut document = Document::new(WorkbookId(0), SpaceId(0), 1, book, None, Vec::new());
        let reader = document.begin_read().unwrap();
        let reading = read_shared(&reader);
        document.set_zoom(SheetZoom::new(70).unwrap());
        document.queue(edit);
        let (shared, edits) = document.take_batch().unwrap();
        assert_eq!(reading.zoom(SheetId(0)).percent(), 100);
        drop(reading);
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        assert!(document.finish_batch(document.generation()));
        document
    }

    fn percents(document: &Document) -> Vec<u16> {
        let zooms = document.zooms().all();
        zooms.iter().map(|zoom| zoom.percent()).collect()
    }

    #[test]
    fn a_copy_of_a_sheet_opens_at_the_zoom_that_waited_for_the_workbook() {
        use zenkai_engine::Engine;
        let document =
            edited_after_a_zoom_that_waits(Box::new(|book| book.duplicate_sheet(SheetId(0))));
        assert_eq!(percents(&document), [70, 70, 100]);
        assert!(document.zooms.waiting().is_empty());
    }

    #[test]
    fn a_deleted_sheet_comes_back_at_the_zoom_that_waited_for_the_workbook() {
        use zenkai_engine::Engine;
        let mut document =
            edited_after_a_zoom_that_waits(Box::new(|book| book.delete_sheet(SheetId(0))));
        assert_eq!(percents(&document), [100]);
        document.workbook_mut().unwrap().undo().unwrap();
        document.sync_sheets();
        assert_eq!(percents(&document), [70, 100]);
    }

    #[test]
    fn readers_share_the_workbook_with_the_ui() {
        let document = document();
        let job = document.begin_read().unwrap();
        let job_guard = read_shared(&job);
        assert!(document.workbook().is_some());
        assert!(document.begin_read().is_some());
        drop(job_guard);
    }

    #[test]
    fn ui_does_not_wait_for_a_batch_holding_the_write_lock() {
        let mut document = document();
        document.queue(noop());
        let (shared, edits) = document.take_batch().unwrap();
        let guard = shared.write().unwrap();
        assert!(document.workbook().is_none());
        assert!(document.workbook_mut().is_none());
        drop(guard);
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        assert!(document.workbook().is_some());
    }

    #[test]
    fn an_edit_starts_with_the_steps_the_last_one_dropped_freed() {
        use zenkai_engine::Engine;
        let mut book = Workbook::new_empty().unwrap();
        crate::whole_history::fill(&mut book);
        let depth = book.undo_depth();
        let mut document = Document::new(WorkbookId(0), SpaceId(0), 1, book, None, Vec::new());
        document.queue(Box::new(|book| {
            book.set_input(SheetId(0), CellPos::default(), "past the limit")
        }));
        document.queue(Box::new(move |book| {
            book.take_back_past(depth)?;
            assert!(
                book.dropped_undo_steps() > 0,
                "nothing is left to give back"
            );
            Ok(())
        }));
        let (shared, edits) = document.take_batch().unwrap();
        assert!(run_batch_serving(&shared, edits, None).is_empty());
    }

    #[test]
    fn a_batch_follows_the_review_where_its_edits_run() {
        use crate::agent_review::{Written, cells_in, changes_since};
        let mut document = document();
        let (sheet, first) = (SheetId(0), CellPos::default());
        let written = {
            let mut book = document.workbook.write().unwrap();
            let before = cells_in(&book, sheet, Range::single(first));
            book.set_input(sheet, first, "0").unwrap();
            let changes = changes_since(&book, sheet, before);
            Written::now(&book, sheet, changes)
        };
        let names = ["agent", "Sheet1", "write"].map(str::to_string);
        let [agent, sheet_name, description] = names;
        document
            .review
            .record(agent, sheet_name, description, written);
        document.queue(Box::new(move |book| book.insert_rows(sheet, first.row, 1)));
        let (shared, edits) = document.take_batch().unwrap();
        run_batch_serving(&shared, edits, None);
        assert!(document.review.marks(sheet).contains(&first));
        assert!(document.finish_batch(document.generation()));
        assert_eq!(document.finish_review().unwrap().lost, 0);
        let moved = CellPos::parse_a1("A2").unwrap();
        assert_eq!(
            document.review.marks(sheet),
            std::collections::HashSet::from([moved])
        );
        assert!(document.take_batch().is_none());
        assert!(document.finish_review().is_none());
    }

    #[test]
    fn reads_and_second_batches_wait_for_the_running_batch() {
        let mut document = document();
        document.queue(noop());
        let generation = document.generation();
        assert!(document.take_batch().is_some());
        document.queue(noop());
        assert!(document.take_batch().is_none());
        assert!(document.begin_read().is_none());
        assert!(document.finish_batch(generation));
        assert!(document.take_batch().is_some());
    }

    #[test]
    fn a_save_or_autosave_waits_for_the_one_running() {
        let mut document = document();
        let generation = document.generation();
        assert!(document.begin_file_job(FileJob::Saving).is_some());
        assert_eq!(document.file_job(), FileJob::Saving);
        assert!(document.begin_file_job(FileJob::Saving).is_none());
        assert!(document.begin_file_job(FileJob::Autosaving).is_none());
        assert!(document.begin_read().is_some());
        document.end_file_job(generation);
        assert!(document.begin_file_job(FileJob::Autosaving).is_some());
        assert!(document.begin_file_job(FileJob::Saving).is_none());
    }

    fn csv_document() -> Document {
        let mut document = document();
        document.csv = Some(CsvBinding::unresolved());
        document
    }

    #[test]
    fn a_csv_learns_of_what_it_cannot_hold_and_not_of_typing_or_moving_lines() {
        use zenkai_engine::Engine;
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let b2 = CellPos::parse_a1("B2").unwrap();
        let mut document = csv_document();
        let generation = document.generation();
        let binding = |document: &Document| document.csv.clone().unwrap();

        {
            let mut workbook = document.workbook.write().unwrap();
            workbook.set_input(sheet, a1, "1").unwrap();
            workbook.clear(sheet, Range::single(a1)).unwrap();
        }
        document.finish_batch(generation);
        assert!(!binding(&document).introduced.any());

        {
            let mut workbook = document.workbook.write().unwrap();
            workbook
                .insert_rows(sheet, zenkai_types::RowIdx::clamped(1), 1)
                .unwrap();
            workbook.rename_sheet(sheet, "Prices").unwrap();
        }
        document.finish_batch(generation);
        assert!(!binding(&document).introduced.any());
        assert_eq!(binding(&document).log.changes().count(), 2);

        document
            .workbook
            .write()
            .unwrap()
            .set_column_width(sheet, zenkai_types::ColIdx::clamped(0), 120.0)
            .unwrap();
        document.finish_batch(generation);
        assert!(binding(&document).introduced.formatting);
        assert!(!binding(&document).introduced.number_formats);

        {
            let mut workbook = document.workbook.write().unwrap();
            workbook
                .apply_style(
                    sheet,
                    Range::single(a1),
                    zenkai_types::StyleChange::Bold(true),
                )
                .unwrap();
            let copied = workbook.copy(sheet, Range::single(a1)).unwrap();
            workbook.paste(sheet, b2, &copied, false).unwrap();
        }
        document.finish_batch(generation);
        assert!(binding(&document).introduced.number_formats);
    }

    #[test]
    fn a_csv_that_leaves_memory_takes_the_changes_no_batch_noted_or_distrusts_its_log() {
        use zenkai_engine::Engine;
        let document = csv_document();
        document
            .workbook
            .write()
            .unwrap()
            .set_input(SheetId(0), CellPos::default(), "1")
            .unwrap();
        assert!(document.csv.clone().unwrap().log.is_empty());
        let settled = document.settled_csv().unwrap();
        assert_eq!(settled.log.changes().count(), 1);
        assert!(!settled.log.has_lost());

        let shared = Arc::clone(&document.workbook);
        let held = shared.write().unwrap();
        assert!(document.settled_csv().unwrap().log.has_lost());
        drop(held);
    }

    #[test]
    fn what_the_reading_did_is_the_baseline_and_only_what_follows_is_an_edit() {
        use zenkai_engine::Engine;
        let sheet = SheetId(0);
        let mut document = document();
        let generation = document.generation();
        document
            .workbook
            .write()
            .unwrap()
            .set_column_width(sheet, zenkai_types::ColIdx::clamped(0), 120.0)
            .unwrap();
        document.bind_csv(CsvOptions::exported_as(zenkai_formats::Delimiter::Comma));
        document.finish_batch(generation);
        assert!(!document.csv.clone().unwrap().introduced.any());

        document
            .workbook
            .write()
            .unwrap()
            .set_row_height(sheet, zenkai_types::RowIdx::clamped(0), 40.0)
            .unwrap();
        document.finish_batch(generation);
        assert!(document.csv.clone().unwrap().introduced.formatting);
    }

    #[test]
    fn a_busy_workbook_leaves_the_counts_for_the_next_batch_that_can_read_them() {
        use zenkai_engine::Engine;
        let sheet = SheetId(0);
        let mut document = csv_document();
        let generation = document.generation();
        document
            .workbook
            .write()
            .unwrap()
            .set_column_width(sheet, zenkai_types::ColIdx::clamped(0), 120.0)
            .unwrap();
        let shared = Arc::clone(&document.workbook);
        let held = shared.write().unwrap();
        document.finish_batch(generation);
        drop(held);
        assert!(!document.csv.clone().unwrap().introduced.any());

        document.finish_batch(generation);
        assert!(document.csv.clone().unwrap().introduced.formatting);
    }

    #[test]
    fn a_save_pressed_during_a_csv_export_runs_after_it() {
        let mut document = document();
        let generation = document.generation();
        assert!(document.begin_file_job(FileJob::Saving).is_some());
        document.request_save();
        document.end_file_job(generation);
        assert_eq!(
            document.settle_save(generation, JobEnd::Autosaved),
            AfterJob::SaveAgain
        );
    }

    #[test]
    fn a_stale_save_does_not_release_the_new_documents_job() {
        let old = document();
        let stale = old.generation();
        let mut current = document();
        assert!(current.begin_file_job(FileJob::Saving).is_some());
        current.end_file_job(stale);
        assert_eq!(current.file_job(), FileJob::Saving);
    }

    #[test]
    fn a_snapshot_is_written_without_the_lock() {
        let document = document();
        let shared = document.begin_read().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        write_snapshot(
            &shared,
            FileJob::Autosaving,
            &target,
            SaveTarget::Copy,
            |snapshot| {
                assert!(shared.try_write().is_ok(), "the read lock is still held");
                zenkai_engine::save_xlsx(snapshot)
            },
        )
        .unwrap();
        assert!(std::fs::read(&target).unwrap().starts_with(b"PK"));
    }

    #[test]
    fn an_edit_cancels_the_running_autosave_and_a_new_one_starts_clean() {
        let mut document = document();
        let generation = document.generation();
        assert!(document.begin_file_job(FileJob::Autosaving).is_some());
        let cancel = document.autosave_cancel();
        assert!(!cancel.load(Ordering::Relaxed));
        document.queue(noop());
        assert!(cancel.load(Ordering::Relaxed));
        document.end_file_job(generation);
        let (_, edits) = document.take_batch().unwrap();
        assert_eq!(edits.len(), 1);
        let shared = Arc::clone(&document.workbook);
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        document.finish_batch(generation);
        assert!(document.begin_file_job(FileJob::Autosaving).is_some());
        assert!(!document.autosave_cancel().load(Ordering::Relaxed));
    }

    #[test]
    fn the_recovery_copy_is_stale_from_the_first_edit_it_misses() {
        let mut document = document();
        assert!(document.recovery_stale_for().is_none());
        document.queue(noop());
        assert!(document.recovery_stale_for().is_some());
        document.recovery_written(document.edit_count());
        assert!(document.recovery_stale_for().is_none());
        assert!(document.has_recovery_copy());
        let at_start = document.edit_count();
        document.queue(noop());
        document.recovery_written(at_start);
        assert!(document.recovery_stale_for().is_some());
    }

    fn autosaved_document() -> Document {
        let mut document = document();
        document.path = Some(PathBuf::from("book.xlsx"));
        document.queue(noop());
        document.dirty = true;
        document.recovery_written(document.edit_count());
        assert!(document.has_recovery_copy());
        document
    }

    #[test]
    fn a_save_retires_the_recovery_copy_and_a_clean_document_owes_none() {
        let mut document = autosaved_document();
        document.dirty = false;
        document.recovery_superseded_by_save();
        assert!(!document.has_recovery_copy());
        assert!(!document.recovery_is_current());
        assert_eq!(document.recovery_stale_for(), None);
        assert!(document.since_last_autosave_attempt() < Duration::from_secs(5));
    }

    #[test]
    fn an_edit_made_during_a_save_waits_one_interval_for_its_first_copy() {
        let mut document = autosaved_document();
        document.queue(noop());
        document.recovery_superseded_by_save();
        assert!(!document.has_recovery_copy());
        assert!(document.recovery_stale_for().is_some());
        let every = Duration::from_secs(60);
        let due = |waited: Duration, idle: Duration| {
            crate::autosave::due(Some(idle), waited, document.recovery_stale_for(), every)
        };
        let paused = crate::autosave::AUTOSAVE_IDLE;
        assert_eq!(due(Duration::ZERO, paused), crate::autosave::Due::No);
        assert_eq!(due(every, paused), crate::autosave::Due::AfterPause);
    }

    #[test]
    fn the_first_edit_after_a_save_restarts_the_staleness_clock() {
        let mut document = document();
        document.path = Some(PathBuf::from("book.xlsx"));
        document.queue(noop());
        document.dirty = true;
        document.recovery_stale_since = Instant::now().checked_sub(Duration::from_secs(3600));
        document.dirty = false;
        document.queue(noop());
        document.dirty = true;
        let stale = document.recovery_stale_for().unwrap();
        let every = Duration::from_secs(60);
        let due = crate::autosave::due(Some(Duration::ZERO), every, Some(stale), every);
        assert_ne!(due, crate::autosave::Due::Overdue);
    }

    fn saved_beside_its_copy(mut document: Document) -> Document {
        let seen = |seconds| FileSeen {
            stamp: None,
            at: std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
        };
        document.guard_file(seen(1));
        for saved_at in [2, 3] {
            document.keep_recovery_copy_through_save(document.edit_count());
            document.guard_file(seen(saved_at));
        }
        document
    }

    fn recorded_file(document: &Document) -> u64 {
        let seen = document.to_link().rested.unwrap().file;
        seen.at
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    #[test]
    fn a_copy_older_than_a_save_is_recorded_with_the_file_it_was_made_against() {
        let mut edited = autosaved_document();
        edited.queue(noop());
        let mut document = saved_beside_its_copy(edited);
        assert_eq!(recorded_file(&document), 1);

        document.recovery_written(document.edit_count());
        assert_eq!(recorded_file(&document), 3);
    }

    #[test]
    fn a_copy_written_by_a_close_is_recorded_with_the_file_of_now() {
        let mut edited = autosaved_document();
        edited.queue(noop());
        let mut document = saved_beside_its_copy(edited);
        document.mark_recovery_adopted();
        assert_eq!(recorded_file(&document), 3);
    }

    #[test]
    fn a_copy_that_holds_what_was_saved_or_none_is_recorded_with_the_new_file() {
        assert_eq!(
            recorded_file(&saved_beside_its_copy(autosaved_document())),
            3
        );
        let mut without_copy = document();
        without_copy.path = Some(PathBuf::from("book.csv"));
        without_copy.queue(noop());
        assert_eq!(recorded_file(&saved_beside_its_copy(without_copy)), 3);
    }

    #[test]
    fn a_workbook_has_no_recovery_copy_until_one_is_written_or_adopted() {
        let mut document = document();
        assert!(!document.has_recovery_copy());
        document.mark_recovery_adopted();
        assert!(document.has_recovery_copy());
        document.set_autosaved_at(None);
        assert!(!document.has_recovery_copy());
    }

    #[test]
    fn a_cancelled_snapshot_skips_the_write() {
        let document = document();
        let shared = document.begin_read().unwrap();
        let cancelled = AtomicBool::new(true);
        let outcome = write_snapshot_unless(
            &shared,
            FileJob::Autosaving,
            Path::new("unused.xlsx"),
            SaveTarget::Copy,
            &cancelled,
            |_| panic!("the old recovery copy must stay untouched"),
        );
        assert_eq!(outcome.unwrap(), SnapshotOutcome::Abandoned);
    }

    #[test]
    fn an_uncancelled_snapshot_is_written() {
        let document = document();
        let shared = document.begin_read().unwrap();
        let cancelled = AtomicBool::new(false);
        let outcome = write_snapshot_unless(
            &shared,
            FileJob::Autosaving,
            Path::new("unused.xlsx"),
            SaveTarget::Copy,
            &cancelled,
            |_| Ok(()),
        );
        assert_eq!(
            outcome.unwrap(),
            SnapshotOutcome::Written { lacks: Vec::new() }
        );
    }

    #[test]
    fn a_failed_snapshot_write_is_reported() {
        let document = document();
        let shared = document.begin_read().unwrap();
        let target = Path::new("unused.xlsx");
        let failed = write_snapshot(&shared, FileJob::Saving, target, SaveTarget::Copy, |_| {
            Err(EngineError::VerifyFailed("disk full".to_string()))
        });
        assert!(matches!(failed, Err(EngineError::VerifyFailed(_))));
    }

    fn saved_then_changed_by_another_program(target: &Path) -> Workbook {
        let a1 = CellPos::default();
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), a1, "first").unwrap();
        zenkai_engine::save_xlsx(book.save_snapshot(target, SaveTarget::Document).unwrap())
            .unwrap();
        let mut other = Workbook::new_empty().unwrap();
        other.set_input(SheetId(0), a1, "someone else's").unwrap();
        zenkai_engine::save_xlsx(other.save_snapshot(target, SaveTarget::Copy).unwrap()).unwrap();
        book.set_input(SheetId(0), a1, "mine").unwrap();
        book
    }

    fn saved_text(path: &Path) -> String {
        let reopened = zenkai_engine::open_xlsx(path).unwrap().workbook;
        reopened.cell(SheetId(0), CellPos::default()).text
    }

    fn write_counting(
        shared: &RwLock<Workbook>,
        target: &Path,
        kind: SaveTarget,
    ) -> (Result<(), EngineError>, u32) {
        let attempts = std::cell::Cell::new(0);
        let written = write_snapshot(shared, FileJob::Saving, target, kind, |snapshot| {
            attempts.set(attempts.get() + 1);
            zenkai_engine::save_xlsx(snapshot)
        });
        (written.map(|_| ()), attempts.get())
    }

    #[test]
    fn a_save_over_a_file_another_program_changed_asks_and_writes_on_replace() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let shared = RwLock::new(saved_then_changed_by_another_program(&target));
        let asked = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            None,
            zenkai_engine::save_xlsx,
        );
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(saved_text(&target), "someone else's");
        let replaced = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Replace,
            None,
            zenkai_engine::save_xlsx,
        );
        assert!(matches!(replaced, Ok(DocumentSave::Written { .. })));
        assert_eq!(saved_text(&target), "mine");
    }

    // A workbook restored from a recovery copy whose file was then moved under the session's
    // own name, with the target as the user's file left alone or changed since.
    fn restored_from_a_moved_copy(
        dir: &Path,
        target: &Path,
    ) -> (RwLock<Workbook>, crate::entry::FileSeen) {
        let copy = dir.join("autosave-old.xlsx");
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), CellPos::default(), "first")
            .unwrap();
        zenkai_engine::save_xlsx(book.save_snapshot(target, SaveTarget::Document).unwrap())
            .unwrap();
        let seen = crate::entry::FileSeen {
            stamp: None,
            at: Stamp::of(target).unwrap().modified(),
        };
        book.set_input(SheetId(0), CellPos::default(), "mine")
            .unwrap();
        zenkai_engine::save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        let shared = RwLock::new(zenkai_engine::open_xlsx(&copy).unwrap().workbook);
        std::fs::rename(&copy, dir.join("autosave-7.xlsx")).unwrap();
        (shared, seen)
    }

    #[test]
    fn a_restored_workbook_saves_in_place_when_its_file_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let (shared, seen) = restored_from_a_moved_copy(dir.path(), &target);
        let saved = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            Some(seen),
            zenkai_engine::save_xlsx,
        );
        assert!(
            matches!(saved, Ok(DocumentSave::Written { .. })),
            "{saved:?}"
        );
        assert_eq!(saved_text(&target), "mine");
    }

    #[test]
    fn a_restored_workbook_asks_when_its_file_changed_in_between() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let (shared, seen) = restored_from_a_moved_copy(dir.path(), &target);
        std::fs::File::options()
            .write(true)
            .open(&target)
            .unwrap()
            .set_modified(seen.at + Duration::from_secs(5))
            .unwrap();
        let asked = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            Some(seen),
            zenkai_engine::save_xlsx,
        );
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(saved_text(&target), "first");
    }

    // A document with no engine stamp, as after a conflict cleared it, written to a session
    // record and read back.
    fn restored_through_the_session(
        dir: &Path,
        target: &Path,
        guard: Option<FileSeen>,
    ) -> crate::entry::Link {
        let mut document = Document::new(
            WorkbookId(1),
            crate::spaces::SpaceId(0),
            1,
            Workbook::new_empty().unwrap(),
            Some(target.to_path_buf()),
            Vec::new(),
        );
        if let Some(seen) = guard {
            document.guard_file(seen);
        }
        let mut link = document.to_link();
        link.recovery = Some(dir.join("autosave-7.xlsx"));
        let record = crate::session::record_of(&link, true);
        crate::session::link_of(&record, WorkbookId(1), crate::spaces::SpaceId(0), Some(dir))
    }

    #[test]
    fn a_restored_workbook_without_a_guard_asks_and_leaves_its_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let (shared, _) = restored_from_a_moved_copy(dir.path(), &target);
        let asked = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            None,
            zenkai_engine::save_xlsx,
        );
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(saved_text(&target), "first");
    }

    #[test]
    fn a_file_changed_before_the_session_was_written_asks_after_the_restart() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let (shared, _) = restored_from_a_moved_copy(dir.path(), &target);
        let restored = restored_through_the_session(dir.path(), &target, None);
        let asked = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            restored.rested.map(|rested| rested.file),
            zenkai_engine::save_xlsx,
        );
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(saved_text(&target), "first");
    }

    #[test]
    fn an_unchanged_file_saves_in_place_through_a_real_session_record() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let (shared, seen) = restored_from_a_moved_copy(dir.path(), &target);
        let restored = restored_through_the_session(dir.path(), &target, Some(seen));
        let saved = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            restored.rested.map(|rested| rested.file),
            zenkai_engine::save_xlsx,
        );
        assert!(
            matches!(saved, Ok(DocumentSave::Written { .. })),
            "{saved:?}"
        );
        assert_eq!(saved_text(&target), "mine");
    }

    #[test]
    fn a_base_that_is_gone_is_replaced_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        std::fs::write(&target, b"x").unwrap();
        let gone = dir.path().join("autosave-old.xlsx");
        let seen = Some(FileSeen::unknown());
        assert!(retries_whole(
            &unusable(&gone),
            &target,
            ChangedFile::Ask,
            seen
        ));
        assert!(!retries_whole(
            &unusable(&gone),
            &target,
            ChangedFile::Ask,
            None
        ));
        let changed = EngineError::ChangedOnDisk(gone);
        assert!(retries_whole(&changed, &target, ChangedFile::Ask, seen));
    }

    #[test]
    fn a_workbook_standing_on_a_copy_asks_before_replacing_a_file_changed_since_it_rested() {
        use crate::entry::FileSeen;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let copy = dir.path().join("recovery.xlsx");
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), CellPos::default(), "mine")
            .unwrap();
        zenkai_engine::save_xlsx(book.save_snapshot(&target, SaveTarget::Document).unwrap())
            .unwrap();
        let seen = FileSeen {
            stamp: Some(Stamp::of(&target).unwrap()),
            at: std::time::SystemTime::now(),
        };
        zenkai_engine::save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        // The workbook came back from the copy, which knows nothing of the file's stamp.
        let shared = RwLock::new(zenkai_engine::open_xlsx(&copy).unwrap().workbook);

        std::fs::write(&target, b"someone else's work, longer than before").unwrap();
        let asked = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            Some(seen),
            zenkai_engine::save_xlsx,
        );
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"someone else's work, longer than before"
        );
        let replaced = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Replace,
            Some(seen),
            zenkai_engine::save_xlsx,
        );
        assert!(matches!(replaced, Ok(DocumentSave::Written { .. })));
        assert_eq!(saved_text(&target), "mine");
    }

    #[test]
    fn a_recovery_copy_of_a_changed_file_is_written_whole_in_the_same_save() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("book.xlsx");
        let copy = dir.path().join("recovery.xlsx");
        let shared = RwLock::new(saved_then_changed_by_another_program(&original));
        let (written, attempts) = write_counting(&shared, &copy, SaveTarget::Copy);
        written.unwrap();
        assert_eq!(attempts, 2);
        assert_eq!(saved_text(&copy), "mine");
        assert_eq!(saved_text(&original), "someone else's");
    }

    #[test]
    fn a_save_goes_ahead_only_when_it_drops_nothing_unaccepted() {
        let links = [Unsupported::Hyperlinks];
        let both = [Unsupported::Charts, Unsupported::Hyperlinks];
        assert!(allows(&[], &[]));
        assert!(!allows(&[], &links));
        assert!(allows(&links, &links));
        assert!(!allows(&links, &both));
        assert!(allows(&both, &links));
    }

    #[test]
    fn a_save_that_drops_nothing_writes_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let shared = RwLock::new(Workbook::new_empty().unwrap());
        let saved = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            None,
            zenkai_engine::save_xlsx,
        );
        assert_eq!(saved.unwrap(), DocumentSave::Written { kept: Vec::new() });
        assert!(std::fs::read(&target).unwrap().starts_with(b"PK"));
    }

    #[test]
    fn a_save_that_changes_a_pasted_error_value_waits_for_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), CellPos::default(), "#SPILL!")
            .unwrap();
        let shared = RwLock::new(book);
        let lost = vec![Unsupported::ErrorValues];
        let save = |accepted: &[Unsupported]| {
            save_document_file(
                &shared,
                &target,
                accepted,
                ChangedFile::Ask,
                None,
                zenkai_engine::save_xlsx,
            )
            .unwrap()
        };
        let refused = DocumentSave::Refused {
            dropped: lost.clone(),
        };
        assert_eq!(save(&[]), refused);
        assert!(!target.exists());
        assert_eq!(save(&lost), DocumentSave::Written { kept: Vec::new() });
        assert_eq!(saved_text(&target), "#VALUE!");
    }

    // A link on the first sheet to a cell of the second.
    fn linked_file(path: &Path) {
        let mut source = rust_xlsxwriter::Workbook::new();
        let sheet = source.add_worksheet();
        for row in 0..3 {
            sheet.write_number(row, 0, f64::from(row)).unwrap();
        }
        sheet.write_url(6, 0, "internal:Other!A5").unwrap();
        let other = source.add_worksheet().set_name("Other").unwrap();
        other.write_number(4, 0, 5.0).unwrap();
        source.save(path).unwrap();
    }

    #[test]
    fn a_copy_saved_after_an_edit_that_dropped_content_names_it_and_leaves_the_original() {
        use zenkai_engine::Engine;
        use zenkai_types::RowIdx;
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.xlsx");
        let copy = dir.path().join("copy.xlsx");
        linked_file(&original);
        let before = std::fs::read(&original).unwrap();
        let opened = zenkai_engine::open_xlsx(&original).unwrap();
        assert_eq!(opened.unsupported, [Unsupported::Hyperlinks]);
        let mut book = opened.workbook;
        // Zenkai cannot shift where a link points, so a row inserted on its target drops it.
        book.insert_rows(SheetId(1), RowIdx::clamped(1), 1).unwrap();
        let shared = RwLock::new(book);

        let written = write_document_copy(&shared, &copy, zenkai_engine::save_xlsx).unwrap();

        assert_eq!(
            written,
            CopyWritten {
                kept: Vec::new(),
                lacks: vec![Unsupported::Hyperlinks],
            }
        );
        assert_eq!(
            copy_lacks_notice(&written.lacks).unwrap(),
            "The copy does not include: hyperlinks"
        );
        assert!(zenkai_engine::open_xlsx(&copy).is_ok());
        assert_eq!(std::fs::read(&original).unwrap(), before);
    }

    #[test]
    fn a_copy_that_drops_nothing_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.xlsx");
        let copy = dir.path().join("copy.xlsx");
        linked_file(&original);
        let shared = RwLock::new(zenkai_engine::open_xlsx(&original).unwrap().workbook);

        let written = write_document_copy(&shared, &copy, zenkai_engine::save_xlsx).unwrap();

        assert_eq!(written.kept, [Unsupported::Hyperlinks]);
        assert!(written.lacks.is_empty());
        assert_eq!(copy_lacks_notice(&written.lacks), None);
    }

    #[test]
    fn a_restored_document_warns_until_it_is_saved_over_its_file() {
        let mut document = document();
        document.unsupported = vec![Unsupported::Charts, Unsupported::Outline];
        document.restored = Some(Vec::new());
        assert!(!document.may_lose_unseen_content());
        document.restored = Some(vec![Unsupported::Outline]);
        assert!(document.may_lose_unseen_content());
        assert_eq!(document.unseen_losses(), [Unsupported::Outline]);
        document.saved_over_file(vec![Unsupported::Charts]);
        assert_eq!(document.unsupported, [Unsupported::Charts]);
        assert!(!document.may_lose_unseen_content());
    }

    #[test]
    fn the_last_copy_says_what_is_lost_on_top_of_what_the_restored_one_lacked() {
        let written = Some(SystemTime::UNIX_EPOCH);
        let kinds = |document: &Document| document.copy_lacks.clone().unwrap().kinds;
        let mut document = document();
        assert!(!document.recovery_lacks(&[], written));
        assert!(document.recovery_lacks(&[Unsupported::Hyperlinks], written));
        assert_eq!(kinds(&document), [Unsupported::Hyperlinks]);
        document.recovery_lacks(&[], written);
        assert_eq!(kinds(&document), []);
        assert_eq!(document.unsupported, [Unsupported::Hyperlinks]);

        document.restored = Some(vec![Unsupported::Outline]);
        document.recovery_lacks(&[Unsupported::Charts], written);
        assert_eq!(
            kinds(&document),
            [Unsupported::Charts, Unsupported::Outline]
        );
        assert_eq!(document.unseen_losses(), [Unsupported::Outline]);
        document.recovery_lacks(&[], written);
        assert_eq!(kinds(&document), [Unsupported::Outline]);
        document.recovery_lacks(&[], None);
        assert_eq!(document.copy_lacks, None);
    }

    #[test]
    fn the_recovery_copy_is_current_until_the_next_edit() {
        let mut document = document();
        assert!(!document.recovery_is_current());
        document.set_autosaved_at(Some(document.edit_count()));
        assert!(document.recovery_is_current());
        document.queue(noop());
        assert!(!document.recovery_is_current());
        document.set_autosaved_at(Some(document.edit_count()));
        document.set_autosaved_at(None);
        assert!(!document.recovery_is_current());
    }

    #[test]
    fn edits_run_in_queue_order() {
        use std::sync::Mutex;
        let mut document = document();
        let order = Arc::new(Mutex::new(Vec::new()));
        for n in 0..3 {
            let order = Arc::clone(&order);
            document.queue(Box::new(move |_| {
                order.lock().unwrap().push(n);
                Ok(())
            }));
        }
        let (shared, edits) = document.take_batch().unwrap();
        assert!(run_batch_serving(&shared, edits, None).is_empty());
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn poisoned_lock_stays_readable() {
        let document = document();
        let shared = document.begin_read().unwrap();
        let poisoner = Arc::clone(&shared);
        let joined = std::thread::spawn(move || {
            let _guard = poisoner.write().unwrap();
            panic!("job failed");
        })
        .join();
        assert!(joined.is_err());
        assert!(document.workbook().is_some());
        assert!(document.workbook_mut().is_some());
    }

    fn unusable(path: &Path) -> EngineError {
        EngineError::BaseUnusable {
            path: path.to_path_buf(),
            reason: "test".to_string(),
        }
    }

    #[test]
    fn an_unusable_base_is_replaced_without_asking_only_for_another_target() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("book.xlsx");
        let other = dir.path().join("recovery.xlsx");
        std::fs::write(&base, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();
        assert!(!retries_whole(
            &unusable(&base),
            &base,
            ChangedFile::Ask,
            None
        ));
        assert!(retries_whole(
            &unusable(&base),
            &base,
            ChangedFile::Replace,
            None
        ));
        assert!(retries_whole(
            &unusable(&base),
            &other,
            ChangedFile::Ask,
            None
        ));
    }

    #[test]
    fn a_path_that_cannot_be_resolved_is_assumed_to_be_the_same_file_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone.xlsx");
        let spelled = dir.path().join("sub").join("..").join("gone.xlsx");
        assert!(files::same_file(
            &missing,
            &spelled,
            files::Unresolved::AssumeSame
        ));
        assert!(!files::same_file(
            &missing,
            &spelled,
            files::Unresolved::ComparePaths
        ));
    }

    #[test]
    fn a_save_over_a_deleted_file_is_written_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let shared = open_with_damaged_file(&target);
        std::fs::remove_file(&target).unwrap();
        let saved = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            None,
            zenkai_engine::save_xlsx,
        );
        assert!(
            matches!(saved, Ok(DocumentSave::Written { .. })),
            "{saved:?}"
        );
        assert_eq!(saved_text(&target), "mine");
    }

    #[test]
    fn a_changed_target_asks_and_other_errors_never_retry() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let other = dir.path().join("other.xlsx");
        std::fs::write(&target, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();
        let changed = |path: &Path| EngineError::ChangedOnDisk(path.to_path_buf());
        assert!(!retries_whole(
            &changed(&target),
            &target,
            ChangedFile::Ask,
            None
        ));
        assert!(retries_whole(
            &changed(&target),
            &target,
            ChangedFile::Replace,
            None
        ));
        assert!(retries_whole(
            &changed(&other),
            &target,
            ChangedFile::Ask,
            None
        ));
        let full = EngineError::VerifyFailed("disk full".to_string());
        assert!(!retries_whole(&full, &target, ChangedFile::Replace, None));
    }

    fn damaged_keeping_stamp(path: &Path) {
        let stamp = std::fs::metadata(path).unwrap();
        std::fs::write(path, vec![0u8; stamp.len() as usize]).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(stamp.modified().unwrap()).unwrap();
    }

    fn open_with_damaged_file(target: &Path) -> RwLock<Workbook> {
        let a1 = CellPos::default();
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), a1, "first").unwrap();
        zenkai_engine::save_xlsx(book.save_snapshot(target, SaveTarget::Document).unwrap())
            .unwrap();
        let mut book = zenkai_engine::open_xlsx(target).unwrap().workbook;
        damaged_keeping_stamp(target);
        book.set_input(SheetId(0), a1, "mine").unwrap();
        RwLock::new(book)
    }

    #[test]
    fn a_save_over_an_unusable_file_stops_without_writing_until_replace_is_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let shared = open_with_damaged_file(&target);
        let before = std::fs::read(&target).unwrap();
        let asked = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Ask,
            None,
            zenkai_engine::save_xlsx,
        );
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(std::fs::read(&target).unwrap(), before);
        let replaced = save_document_file(
            &shared,
            &target,
            &[],
            ChangedFile::Replace,
            None,
            zenkai_engine::save_xlsx,
        );
        assert!(matches!(replaced, Ok(DocumentSave::Written { .. })));
        assert_eq!(saved_text(&target), "mine");
    }

    // Saved with a formula filled down on each sheet, whose first cell was then changed: the
    // rows a save would copy take their formula from it.
    fn first_of_each_filled_column_changed(target: &Path, sheets: u32) -> RwLock<Workbook> {
        let mut book = Workbook::new_empty().unwrap();
        let first = CellPos::parse_a1("H1").unwrap();
        for sheet in (0..sheets).map(SheetId) {
            if sheet.0 > 0 {
                book.add_sheet().unwrap();
            }
            book.set_input(sheet, first, "=A1+1").unwrap();
            book.fill(sheet, Range::parse_a1("H1:H300").unwrap(), true)
                .unwrap();
        }
        zenkai_engine::save_xlsx(book.save_snapshot(target, SaveTarget::Document).unwrap())
            .unwrap();
        for sheet in (0..sheets).map(SheetId) {
            book.set_input(sheet, first, "=A1+2").unwrap();
        }
        RwLock::new(book)
    }

    #[test]
    fn a_changed_first_formula_of_a_filled_column_is_saved_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        for sheets in [1, 3] {
            let target = dir.path().join(format!("{sheets}.xlsx"));
            let shared = first_of_each_filled_column_changed(&target, sheets);
            let attempts = std::cell::Cell::new(0);
            let saved =
                save_document_file(&shared, &target, &[], ChangedFile::Ask, None, |snapshot| {
                    attempts.set(attempts.get() + 1);
                    zenkai_engine::save_xlsx(snapshot)
                });
            assert!(
                matches!(saved, Ok(DocumentSave::Written { .. })),
                "{sheets} sheets: {saved:?}"
            );
            assert_eq!(attempts.get(), sheets + 1, "one more for each sheet");
            assert_changed_first_formulas(&target, sheets);
        }
    }

    fn assert_changed_first_formulas(path: &Path, sheets: u32) {
        let reopened = zenkai_engine::open_xlsx(path).unwrap().workbook;
        for sheet in (0..sheets).map(SheetId) {
            let input = |a1: &str| reopened.input(sheet, CellPos::parse_a1(a1).unwrap());
            assert_eq!(
                [input("H1"), input("H2"), input("H300")],
                ["=A1+2", "=A2+1", "=A300+1"]
            );
        }
    }

    #[test]
    fn a_recovery_copy_is_written_when_no_sheet_can_copy_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let recovery = dir.path().join("recovery.xlsx");
        let shared = first_of_each_filled_column_changed(&target, 3);
        let (written, attempts) = write_counting(&shared, &recovery, SaveTarget::Copy);
        assert!(written.is_ok(), "{written:?}");
        assert_eq!(attempts, 4);
        assert_changed_first_formulas(&recovery, 3);
    }

    // The workbook copies rows from the recovery copy, whose stamp says nothing of its file.
    #[test]
    fn a_restored_workbook_asks_when_its_file_changes_before_a_sheet_is_written_whole() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let copy = dir.path().join("recovery.xlsx");
        first_of_each_filled_column_changed(&copy, 1);
        std::fs::copy(&copy, &target).unwrap();
        let seen = FileSeen {
            stamp: Some(Stamp::of(&target).unwrap()),
            at: std::time::SystemTime::now(),
        };
        let mut book = zenkai_engine::open_xlsx(&copy).unwrap().workbook;
        book.set_input(SheetId(0), CellPos::parse_a1("H1").unwrap(), "=A1+2")
            .unwrap();
        let shared = RwLock::new(book);
        let theirs = b"written by another program meanwhile";
        let attempts = std::cell::Cell::new(0);
        let save = |snapshot| {
            attempts.set(attempts.get() + 1);
            let saved = zenkai_engine::save_xlsx(snapshot);
            assert!(matches!(saved, Err(EngineError::RowsNotCopied { .. })));
            std::fs::write(&target, theirs).unwrap();
            saved
        };
        let asked = save_document_file(&shared, &target, &[], ChangedFile::Ask, Some(seen), save);
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(attempts.get(), 1);
        assert_eq!(std::fs::read(&target).unwrap(), theirs);
    }

    // Sparklines stay while the rows of their sheet are copied, and a row without its number
    // cannot be.
    fn sparklines_beside_a_row_without_its_number(path: &Path) {
        let mut source = rust_xlsxwriter::Workbook::new();
        let sheet = source.add_worksheet();
        sheet.write_string(0, 1, "text").unwrap();
        for row in 0..200 {
            sheet.write_number(row, 0, f64::from(row)).unwrap();
        }
        let sparkline = rust_xlsxwriter::Sparkline::new().set_range("Sheet1!$A$1:$A$9");
        sheet.add_sparkline(0, 4, &sparkline).unwrap();
        let bytes = source.save_to_buffer().unwrap();
        let edited = with_part_edited(bytes, "xl/worksheets/sheet1.xml", "<row r=\"100\"", "<row");
        std::fs::write(path, edited).unwrap();
    }

    fn with_part_edited(bytes: Vec<u8>, part: &str, from: &str, to: &str) -> Vec<u8> {
        use std::io::{Cursor, Read, Write};
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let name = entry.name().unwrap().into_owned();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            if name == part {
                assert!(text.contains(from), "{text}");
                text = text.replacen(from, to, 1);
            }
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn a_renamed_sheet_the_file_cannot_follow_waits_for_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let mut source = rust_xlsxwriter::Workbook::new();
        let sheet = source.add_worksheet();
        sheet.write_string(0, 0, "text").unwrap();
        let mut chart = rust_xlsxwriter::Chart::new(rust_xlsxwriter::ChartType::Line);
        chart.add_series().set_values("Sheet1!$B$1:$B$3");
        sheet.insert_chart(2, 2, &chart).unwrap();
        source.add_worksheet();
        let bytes = source.save_to_buffer().unwrap();
        let uncertain = "Sheet1:Sheet2!$B$1:$B$3";
        let edited = with_part_edited(bytes, "xl/charts/chart1.xml", "Sheet1!$B$1:$B$3", uncertain);
        std::fs::write(&target, &edited).unwrap();
        let mut book = zenkai_engine::open_xlsx(&target).unwrap().workbook;
        book.rename_sheet(SheetId(0), "Sales").unwrap();
        let shared = RwLock::new(book);
        let save = |accepted: &[Unsupported]| {
            let write = zenkai_engine::save_xlsx;
            save_document_file(&shared, &target, accepted, ChangedFile::Ask, None, write).unwrap()
        };
        let DocumentSave::Refused { dropped } = save(&[]) else {
            panic!("the chart goes without a word");
        };
        assert!(dropped.contains(&Unsupported::Charts), "{dropped:?}");
        assert_eq!(std::fs::read(&target).unwrap(), edited);
        assert!(matches!(save(&dropped), DocumentSave::Written { .. }));
        let written = zenkai_engine::open_xlsx(&target).unwrap().workbook;
        assert_eq!(written.sheets()[0].name, "Sales");
        assert_eq!(saved_text(&target), "text");
    }

    #[test]
    fn a_sheet_that_would_lose_content_written_whole_waits_for_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        sparklines_beside_a_row_without_its_number(&target);
        let before = std::fs::read(&target).unwrap();
        let mut book = zenkai_engine::open_xlsx(&target).unwrap().workbook;
        book.set_input(SheetId(0), CellPos::default(), "mine")
            .unwrap();
        let shared = RwLock::new(book);
        let attempts = std::cell::Cell::new(0);
        let save = |accepted: &[Unsupported]| {
            save_document_file(
                &shared,
                &target,
                accepted,
                ChangedFile::Ask,
                None,
                |snapshot| {
                    attempts.set(attempts.get() + 1);
                    zenkai_engine::save_xlsx(snapshot)
                },
            )
            .unwrap()
        };
        let lost = vec![Unsupported::Sparklines];
        let refused = DocumentSave::Refused {
            dropped: lost.clone(),
        };
        assert_eq!(save(&[]), refused);
        assert_eq!(attempts.get(), 1, "the rows were tried and nothing else");
        assert_eq!(std::fs::read(&target).unwrap(), before);
        assert!(matches!(save(&lost), DocumentSave::Written { .. }));
        assert_eq!(saved_text(&target), "mine");
    }

    #[test]
    fn a_file_changed_before_a_sheet_is_written_whole_still_asks() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let shared = first_of_each_filled_column_changed(&target, 1);
        let theirs = b"written by another program meanwhile";
        let asked = save_document_file(&shared, &target, &[], ChangedFile::Ask, None, |snapshot| {
            let saved = zenkai_engine::save_xlsx(snapshot);
            if saved.is_err() {
                std::fs::write(&target, theirs).unwrap();
            }
            saved
        });
        assert_eq!(asked.unwrap(), DocumentSave::BaseChanged);
        assert_eq!(std::fs::read(&target).unwrap(), theirs);
    }

    #[test]
    fn a_recovery_copy_is_written_whole_even_when_the_document_file_is_unusable() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("book.xlsx");
        let recovery = dir.path().join("recovery.xlsx");
        let shared = open_with_damaged_file(&target);
        let before = std::fs::read(&target).unwrap();
        let written = write_snapshot(
            &shared,
            FileJob::Autosaving,
            &recovery,
            SaveTarget::Copy,
            zenkai_engine::save_xlsx,
        );
        assert!(written.is_ok(), "{written:?}");
        assert_eq!(saved_text(&recovery), "mine");
        assert_eq!(std::fs::read(&target).unwrap(), before);
    }

    #[test]
    fn unknown_functions_notice_caps_the_list_at_five_names() {
        let names = |items: &[&str]| items.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();

        assert_eq!(unknown_functions_notice(&[]), None);
        assert_eq!(
            unknown_functions_notice(&names(&["BDP", "COPILOT"])).unwrap(),
            "This workbook uses functions Zenkai does not know: BDP, COPILOT. Their last saved values are kept and not recalculated."
        );
        assert_eq!(
            unknown_functions_notice(&names(&["A", "B", "C", "D", "E"])).unwrap(),
            "This workbook uses functions Zenkai does not know: A, B, C, D, E. Their last saved values are kept and not recalculated."
        );
        assert_eq!(
            unknown_functions_notice(&names(&["A", "B", "C", "D", "E", "F", "G"])).unwrap(),
            "This workbook uses functions Zenkai does not know: A, B, C, D, E, .... Their last saved values are kept and not recalculated."
        );
    }

    fn three_sheets() -> Document {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook.add_sheet().unwrap();
        workbook.add_sheet().unwrap();
        Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new())
    }

    fn hide(document: &mut Document, sheet: u32) {
        document
            .workbook_mut()
            .unwrap()
            .hide_sheet(SheetId(sheet))
            .unwrap();
        document.sync_sheets();
    }

    #[test]
    fn hiding_the_active_sheet_activates_the_next_visible_one_and_undo_brings_it_back() {
        let mut document = three_sheets();
        document.sheet = SheetId(1);
        hide(&mut document, 1);
        assert_eq!(document.sheet, SheetId(2));
        document.workbook_mut().unwrap().undo().unwrap();
        document.sync_sheets();
        assert_eq!(document.sheet, SheetId(1));
    }

    #[test]
    fn staying_on_a_sheet_whose_key_another_one_has_does_not_leave_it() {
        let mut document = three_sheets();
        document.sheet = SheetId(1);
        document.sheet_keys = vec![Some(7), Some(7), Some(8)];
        assert!(document.stay_on_sheet(7));
        assert_eq!(document.sheet, SheetId(1));
    }

    #[test]
    fn hiding_the_last_sheet_of_the_strip_activates_the_one_on_its_left() {
        let mut document = three_sheets();
        document.sheet = SheetId(2);
        hide(&mut document, 2);
        assert_eq!(document.sheet, SheetId(1));
    }

    #[test]
    fn unhiding_activates_the_leftmost_sheet_and_undoing_goes_back_to_where_it_was() {
        let mut document = three_sheets();
        hide(&mut document, 1);
        hide(&mut document, 2);
        assert_eq!(document.sheet, SheetId(0));
        document.note_unhide(vec![SheetId(1), SheetId(2)]);
        document
            .workbook_mut()
            .unwrap()
            .unhide_sheets(&[SheetId(1), SheetId(2)])
            .unwrap();
        document.sync_sheets();
        assert_eq!(document.sheet, SheetId(1));
        document.workbook_mut().unwrap().undo().unwrap();
        document.sync_sheets();
        assert_eq!(document.sheet, SheetId(0));
    }

    #[test]
    fn a_new_document_opens_on_its_first_visible_sheet() {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook.add_sheet().unwrap();
        workbook.hide_sheet(SheetId(0)).unwrap();
        let document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
        assert_eq!(document.sheet, SheetId(1));
    }

    #[test]
    fn the_strip_and_the_version_follow_the_sheet_list_only() {
        let mut document = three_sheets();
        assert_eq!(document.strip().len(), 3);
        assert!(document.is_shown(SheetId(1)));
        assert!(!document.has_hidden_sheets());
        let version = document.sheets_version();
        document.sync_sheets();
        assert_eq!(document.sheets_version(), version);
        hide(&mut document, 1);
        assert_eq!(document.sheets_version(), version + 1);
        assert!(!document.is_shown(SheetId(1)));
        assert!(document.is_shown(SheetId(2)));
        assert!(document.has_hidden_sheets());
        let tabs: Vec<_> = document.strip().iter().map(|tab| tab.id).collect();
        assert_eq!(tabs, [SheetId(0), SheetId(2)]);
    }

    #[test]
    fn a_color_changes_the_sheet_list_and_so_the_version() {
        let mut document = three_sheets();
        let version = document.sheets_version();
        document
            .workbook_mut()
            .unwrap()
            .set_sheet_color(SheetId(0), Some(zenkai_types::Rgb(0x00B050)))
            .unwrap();
        document.sync_sheets();
        assert_eq!(document.sheets_version(), version + 1);
        assert_eq!(document.strip()[0].color, Some(zenkai_types::Rgb(0x00B050)));
    }

    #[test]
    fn strip_ids_stays_in_sync_with_strip() {
        let mut document = three_sheets();
        assert_eq!(document.strip_ids(), [SheetId(0), SheetId(1), SheetId(2)]);
        assert_eq!(document.visible_count, 3);
        assert!(document.can_hide());
        hide(&mut document, 1);
        assert_eq!(document.strip_ids(), [SheetId(0), SheetId(2)]);
        assert_eq!(document.visible_count, 2);
        assert!(document.can_hide());
        hide(&mut document, 2);
        assert_eq!(document.strip_ids(), [SheetId(0)]);
        assert_eq!(document.visible_count, 1);
        assert!(!document.can_hide());
    }

    #[test]
    fn a_batch_with_an_undo_followed_by_a_hide_uses_command_cause() {
        let mut document = three_sheets();
        hide(&mut document, 1);
        assert_eq!(document.sheet, SheetId(0));
        document.note_unhide(vec![SheetId(1)]);
        document
            .workbook_mut()
            .unwrap()
            .unhide_sheets(&[SheetId(1)])
            .unwrap();
        document.sync_sheets();
        assert_eq!(document.sheet, SheetId(1));

        // A cell edit undone in the same batch as hiding Sheet2 must not make sync_sheets
        // treat the hide as an undo of the earlier unhide.
        document
            .workbook_mut()
            .unwrap()
            .set_input(SheetId(1), CellPos::default(), "10")
            .unwrap();
        document.sync_sheets();
        {
            let mut wb = document.workbook_mut().unwrap();
            wb.undo().unwrap();
            wb.hide_sheet(SheetId(1)).unwrap();
        }
        document.sync_sheets();
        assert_eq!(document.sheet, SheetId(2));
    }
}
