use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gpui_kit::*;
use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{Engine, Stamp, Unsupported, Workbook, XlsxReader, open_xlsx_cancellable};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::remove_duplicates::Duplicates;
use super::{Severity, Workspace, file_label};
use crate::agent_settings;
use crate::csv_io;
use crate::document::{self, Document};
use crate::documents::{Installed, Intent, Loaded, Provenance, Step};
use crate::entry::{CsvLoad, Entry, FileSeen, Link, LinkStatus};
use crate::failure::open_failure;
use crate::files::{self, FileLoad, LoadFailure};
use crate::recovery;
use crate::sheet_tabs;
use crate::sheet_zooms;
use crate::text_document::DocumentKind;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenSource {
    Request,
    ReopenClosed,
}

// Whether the user asked for the file just now, its tab loaded lazily, or it came back from
// rest; only the first is news worth a Protected View card, and the last showed its notices
// when it first loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opened {
    Requested,
    Lazy,
    Woken,
}

// A workbook that rested showed its notices when it first loaded, so coming back from rest
// is no news even when the memory copy was lost and the work came from its file or a copy.
fn opened_as(provenance: Provenance, dump_lost: bool) -> Opened {
    if provenance == Provenance::Dump || dump_lost {
        Opened::Woken
    } else {
        Opened::Lazy
    }
}

fn with_time(text: String, started: Option<Instant>) -> String {
    match started {
        Some(started) => format!(
            "{text} {}",
            t!("notice.took_ms", ms = started.elapsed().as_millis())
        ),
        None => text,
    }
}

pub(super) enum LinkLoad {
    Loaded {
        file: Box<FileLoad>,
        provenance: Provenance,
        // The recovery copy the work was read from, to adopt once the workbook is installed.
        copy: Option<PathBuf>,
        recovery_lost: bool,
        // The memory dump could not be read, so the work came back from the recovery copy
        // without its undo history.
        dump_lost: bool,
        // The file is not as the workbook last had it: it changed while the workbook was out
        // of memory, and what loaded is the file as it is now.
        file_changed: bool,
        // The dump this workbook woke from. It goes only once the result is delivered, so a
        // cancelled wake leaves it for the next try.
        spent_dump: Option<PathBuf>,
    },
    Missing,
    Failed(String),
}

impl LinkLoad {
    fn spent_dump(&self) -> Option<PathBuf> {
        match self {
            LinkLoad::Loaded { spent_dump, .. } => spent_dump.clone(),
            LinkLoad::Missing | LinkLoad::Failed(_) => None,
        }
    }
}

enum Arrival {
    Discard(Option<LinkLoad>),
    Deliver {
        load: LinkLoad,
        spent_dump: Option<PathBuf>,
    },
}

// A cancelled load must never spend its dump: the link goes back to waiting and wakes from it.
fn arrival(load: Option<LinkLoad>, delivered: bool) -> Arrival {
    match load {
        Some(load) if delivered => Arrival::Deliver {
            spent_dump: load.spent_dump(),
            load,
        },
        undelivered => Arrival::Discard(undelivered),
    }
}

// A copy of a CSV document's work (a recovery copy, a memory dump) from a session that did not
// record how the file was read: the file shows it. If it cannot be read the options stay unknown
// and a save reads them then, never guessing export defaults.
fn csv_of_copy(link: &Link) -> Option<CsvLoad> {
    let path = link.path.as_deref().filter(|path| {
        link.csv
            .as_ref()
            .is_none_or(|binding| binding.options.is_none())
            && files::opens_as_itself(path)
    })?;
    let options = csv_io::detect_csv_options(path)
        .inspect_err(|error| tracing::warn!(%error, ?path, "the options of a CSV stay unknown"))
        .ok()?;
    Some(CsvLoad {
        options,
        sheet: None,
        seen: link
            .rested
            .as_ref()
            .map_or_else(FileSeen::unknown, |rested| rested.file),
    })
}

// Runs on the background executor. The zooms of a workbook that rested are put back, but never
// over those of a file that changed meanwhile.
fn read_link(link: &Link, reader: XlsxReader, cancel: &Arc<AtomicBool>) -> Option<LinkLoad> {
    let mut load = load_link(link, reader, cancel)?;
    if let LinkLoad::Loaded {
        file,
        provenance,
        file_changed,
        ..
    } = &mut load
        && let Some(rested) = &link.rested
        && (*provenance != Provenance::File || !*file_changed)
    {
        sheet_zooms::put_back(&mut file.workbook, &rested.zooms);
    }
    Some(load)
}

// Runs on the background executor. The recovery copy, when there is one, holds the unsaved
// work and is read instead of the file. None when `cancel` was raised: nothing on disk has
// been touched, so the link is exactly as it was.
fn load_link(link: &Link, reader: XlsxReader, cancel: &Arc<AtomicBool>) -> Option<LinkLoad> {
    let cancelled = || cancel.load(Ordering::Relaxed);
    let hibernation = link
        .rested
        .as_ref()
        .and_then(|rested| rested.hibernation.as_ref());
    let mut dump_lost = false;
    // The file of a workbook that held no unsaved work is the truth if it changed meanwhile.
    let wake_from =
        hibernation.filter(|_| !(holds_only_saved_work(link) && file_changed_since_rest(link)));
    if let Some(hibernation) = wake_from {
        match Workbook::wake(&hibernation.dump, &hibernation.kept) {
            Ok(workbook) => {
                if cancelled() {
                    return None;
                }
                return Some(LinkLoad::Loaded {
                    file: Box::new(FileLoad {
                        workbook,
                        unsupported: Vec::new(),
                        read_only: link.read_only,
                        origin: link.origin.unwrap_or(FileOrigin::Internet),
                        reader_fallback: None,
                        csv: csv_of_copy(link),
                    }),
                    provenance: Provenance::Dump,
                    copy: None,
                    recovery_lost: false,
                    dump_lost: false,
                    file_changed: file_changed_since_rest(link),
                    spent_dump: Some(hibernation.dump.clone()),
                });
            }
            Err(error) => {
                tracing::warn!(%error, "could not wake a hibernated workbook");
                dump_lost = true;
            }
        }
    }
    let mut recovery_lost = link.recovery_lost;
    if let Some(copy) = link.recovery.as_ref().filter(|copy| copy.exists()) {
        match open_xlsx_cancellable(copy, XlsxReader::Fast, cancel) {
            Ok(mut opened) => {
                if cancelled() {
                    return None;
                }
                opened.workbook.read_links_of(link.path.as_deref());
                return Some(LinkLoad::Loaded {
                    file: Box::new(FileLoad {
                        workbook: opened.workbook,
                        unsupported: Vec::new(),
                        read_only: false,
                        // A recovery copy does not record where the work came from; it fails closed.
                        origin: FileOrigin::Internet,
                        reader_fallback: None,
                        csv: csv_of_copy(link),
                    }),
                    provenance: Provenance::Recovery,
                    copy: Some(copy.clone()),
                    recovery_lost: false,
                    dump_lost,
                    file_changed: file_changed_since_rest(link),
                    spent_dump: hibernation.map(|hibernation| hibernation.dump.clone()),
                });
            }
            Err(_) if cancelled() => return None,
            Err(error) => {
                tracing::warn!(%error, "could not read the recovery copy");
                recovery_lost = true;
            }
        }
    } else if link.recovery.is_some() {
        recovery_lost = true;
    }
    if dump_lost && !holds_only_saved_work(link) {
        // The file holds none of the unsaved work, so loading it would show the user an older
        // workbook as if nothing was lost. The link and its dump stay for another try.
        return Some(LinkLoad::Failed(t!("open.hibernation_lost").to_string()));
    }
    let Some(path) = &link.path else {
        return Some(LinkLoad::Missing);
    };
    let loaded = if files::opens_as_itself(path) {
        csv_io::load_csv(
            path,
            link.csv
                .as_ref()
                .and_then(|binding| binding.options.clone()),
        )
    } else {
        files::load_workbook(path, reader, cancel)
    };
    if cancelled() {
        return None;
    }
    Some(match loaded {
        Ok(file) => LinkLoad::Loaded {
            file: Box::new(file),
            provenance: Provenance::File,
            copy: None,
            recovery_lost,
            dump_lost,
            file_changed: changed_while_out_of_memory(link, path),
            spent_dump: hibernation.map(|hibernation| hibernation.dump.clone()),
        },
        Err(LoadFailure::Missing) => LinkLoad::Missing,
        Err(failure) => LinkLoad::Failed(open_failure(path, &failure).text),
    })
}

// What rested without unsaved work has its file to come back from when the dump cannot serve.
fn holds_only_saved_work(link: &Link) -> bool {
    !link.dirty && link.recovery.is_none() && link.path.is_some()
}

fn hibernation_lost_text(name: &str, provenance: Provenance) -> String {
    match provenance {
        Provenance::File => t!("notice.undo_history_lost", name = name),
        Provenance::Dump | Provenance::Recovery => t!("notice.hibernation_lost", name = name),
    }
}

// Checked after the read, so a change between the check and the read is never missed.
fn changed_while_out_of_memory(link: &Link, path: &std::path::Path) -> bool {
    let Some(rested) = &link.rested else {
        return false;
    };
    Stamp::of(path).is_ok_and(|now| rested.file.changed(now))
}

// The unsaved work of a hibernated workbook still stands on the file it was opened from, which
// a later save would overwrite.
fn file_changed_since_rest(link: &Link) -> bool {
    link.path
        .as_deref()
        .is_some_and(|path| changed_while_out_of_memory(link, path))
}

impl Workspace {
    pub(super) fn open_document(
        &mut self,
        workbook: Workbook,
        path: Option<PathBuf>,
        unsupported: Vec<Unsupported>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> WorkbookId {
        self.park_active(window, cx);
        let id = self.documents.open(workbook, path, unsupported);
        if let Some(document) = self.documents.get_mut(id) {
            document.show_selected_sheet();
        }
        self.refuse_orphaned_agent_change(window, cx);
        self.present_active(window, cx);
        if self
            .documents
            .get(id)
            .is_some_and(|document| sheet_tabs::nothing_visible(&document.sheets))
        {
            self.notify(Severity::Info, t!("notice.all_sheets_hidden"), cx);
        }
        id
    }

    pub(super) fn create_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.close_note_editor(window, cx) {
            return;
        }
        match Workbook::new_empty() {
            Ok(workbook) => {
                self.park_active(window, cx);
                self.documents.create(workbook);
                self.present_active(window, cx);
            }
            Err(error) => self.notify(Severity::Error, error.to_string(), cx),
        }
    }

    pub(super) fn switch_to(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.documents.entry(id) {
            None => {}
            Some(Entry::Link(_)) => {
                if !self.close_note_editor(window, cx) {
                    return;
                }
                self.documents.want(id, Intent::Switch);
                self.begin_load(id, window, cx);
            }
            Some(Entry::Loaded(_) | Entry::Text(_) | Entry::Pdf(_) | Entry::Notes(_))
                if self.documents.shown_id() == Some(id) =>
            {
                self.documents.activate(id);
            }
            Some(Entry::Loaded(_) | Entry::Text(_) | Entry::Pdf(_) | Entry::Notes(_)) => {
                if !self.close_note_editor(window, cx) {
                    return;
                }
                self.park_active(window, cx);
                self.documents.activate(id);
                self.present_active(window, cx);
            }
        }
    }

    pub(super) fn step_document(
        &mut self,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.documents.step(step) else {
            return;
        };
        if self.documents.shown_id() == Some(id) {
            return;
        }
        self.switch_to(id, window, cx);
        if self.note_editor.is_some() {
            return;
        }
        let name = self
            .documents
            .entry(id)
            .map(Entry::name)
            .unwrap_or_default();
        let position = self.documents.position_of(id);
        let count = self.documents.len();
        self.notify(
            Severity::Info,
            t!(
                "notice.workbook_position",
                name = name,
                position = position,
                total = count
            ),
            cx,
        );
    }

    // Everything tied to the workbook on screen is put away or dropped: a pending copy,
    // the Format Cells dialog and open bars would otherwise act on the next one.
    pub(super) fn park_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_sheet().is_none() {
            return;
        }
        self.commit_edit_text(window, cx);
        // Open again with a text the engine refuses, and its workbook leaves the screen.
        if let Some((_, text)) = self.grid.update(cx, |grid, cx| grid.take_edit(cx)) {
            self.show_refused_text(text, cx);
        }
        self.drop_note_editor(cx);
        self.drop_waiting_paste(cx);
        if let Some(clip) = self.clipboard_source.take() {
            self.left_copy = Some(clip.left_copy());
        }
        let view = self.grid.read(cx).view_state();
        if let Some(document) = self.documents.active_mut() {
            document.view = view;
        }
        self.error_menu = None;
        self.error_state = None;
        self.reset_note_hover(cx);
        self.disarm_format_painter(crate::format_painter::Input::WorkbookClosedOrSwitched, cx);
        self.grid.update(cx, |grid, cx| grid.set_marquee(&[], cx));
        self.format_dialog = None;
        self.tab_color = None;
        self.unhide = None;
        self.move_copy = None;
        self.size_dialog = None;
        self.paste_special = None;
        self.reset_paste_special_run(cx);
        self.duplicates = Duplicates::Idle;
        self.close_condfmt_dialog();
        self.reset_text_columns();
        self.reset_goal_seek(window, cx);
        self.chart = None;
        self.rename = None;
        self.go_to = None;
    }

    pub(super) fn present_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(version) = self.notices.clear_on_open() {
            crate::updates::mark_announced(cx, version);
        }
        self.withdraw_rules_off_screen(cx);
        if let Some(id) = self.documents.shown_text().map(|text| text.id) {
            self.present_text(id, window, cx);
            return;
        }
        if let Some(id) = self.documents.shown_pdf().map(|pdf| pdf.id) {
            self.present_pdf(id, window, cx);
            return;
        }
        if self.documents.shown_notes().is_some() {
            self.present_notes(window, cx);
            return;
        }
        let Some(view) = self.documents.active().map(|document| document.view) else {
            self.show_empty(window, cx);
            return;
        };
        self.filter_list = None;
        self.forget_find_results();
        self.reset_note_hover(cx);
        let sheet = self.shown_sheet_view(cx);
        self.grid.update(cx, |grid, cx| {
            grid.reset(sheet, cx);
            grid.restore_view(view, cx);
        });
        self.sync_active_note_description(cx);
        self.sync_pending_highlight(cx);
        self.sync_review_marks(cx);
        self.refresh_cells(cx);
        window.set_window_title(&self.window_title());
        let focus = self.grid.focus_handle(cx);
        self.focus_unless_held_strip_has_it(focus, window, cx);
        // After whoever shows it gave its own warnings, which would take the card from this one.
        let since = self.notices.next_id();
        cx.defer_in(window, move |this, _, cx| {
            this.tell_rules_left_out(since, cx)
        });
    }

    fn show_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_stats();
        self.filter_list = None;
        self.filter_bar = None;
        self.clear_sheet_notes(cx);
        self.forget_find_results();
        window.set_window_title(&self.window_title());
        self.focus_unless_held_strip_has_it(self.focus.clone(), window, cx);
        cx.notify();
    }

    pub(super) fn close_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.documents.shown_id() {
            self.close_document(id, window, cx);
        }
    }

    pub(super) fn close_document(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.close_dialog.is_some()
            || self.departure.is_some()
            || self.documents.entry(id).is_none()
        {
            return;
        }
        // Typing in the cell or the formula bar counts as an edit of the document being closed.
        if self.documents.active_id() == Some(id) {
            if !self.close_note_editor(window, cx) {
                return;
            }
            self.park_active(window, cx);
        }
        if !self.documents.holds_unsaved_work(id) {
            self.finish_close(id, window, cx);
            return;
        }
        self.ask_to_close_tab(id, window, cx);
    }

    pub(super) fn finish_close(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_active = self.documents.shown_id() == Some(id);
        if was_active {
            self.park_active(window, cx);
        }
        let recovery_copy = match self.documents.entry(id) {
            Some(Entry::Link(link)) => link.recovery.clone(),
            Some(Entry::Loaded(document)) => {
                self.previews.forget(document.generation());
                self.recovery_dir
                    .as_deref()
                    .map(|directory| recovery::document_file(directory, id))
            }
            Some(Entry::Text(_)) => self
                .recovery_dir
                .as_deref()
                .map(|directory| recovery::text_file(directory, id)),
            Some(Entry::Pdf(_) | Entry::Notes(_)) => None,
            None => None,
        };
        self.forget_text(id);
        self.forget_pdf(id, window, cx);
        self.forget_notes(id);
        if let Some(file) = recovery_copy {
            cx.background_executor()
                .spawn(async move { recovery::remove_with_lock(&file) })
                .detach();
        }
        if let Some(Entry::Link(link)) = self.documents.entry(id)
            && let Some(hibernation) = link
                .rested
                .as_ref()
                .and_then(|rested| rested.hibernation.as_ref())
        {
            let dump = hibernation.dump.clone();
            cx.background_executor()
                .spawn(async move { recovery::remove(&dump) })
                .detach();
        }
        self.large_csv_confirmed.remove(&id);
        self.documents.close(id);
        self.refuse_orphaned_agent_change(window, cx);
        if was_active {
            self.present_active(window, cx);
        }
        cx.notify();
    }

    pub(super) fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.documents.take_reopenable() {
            Some(path) => self.open_path_from(path, OpenSource::ReopenClosed, window, cx),
            None => self.notify(Severity::Info, t!("notice.no_closed_workbook"), cx),
        }
    }

    pub(crate) fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path_from(path, OpenSource::Request, window, cx);
    }

    fn open_path_from(
        &mut self,
        path: PathBuf,
        source: OpenSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_sheet_beside_chat(cx);
        if DocumentKind::of(&path).is_text() {
            self.open_text_file(path, window, cx);
            return;
        }
        if DocumentKind::of(&path).is_pdf() {
            self.open_pdf_file(path, window, cx);
            return;
        }
        if let Some(open) = self.documents.find_by_path(&path) {
            self.switch_to(open, window, cx);
            return;
        }
        if files::is_delimited_text(&path) {
            self.import_csv(path, window, cx);
            return;
        }
        let (load, cancel) = self
            .open_loads
            .start_cancellable(t!("busy.opening", name = file_label(&path)));
        cx.notify();
        let started = Instant::now();
        let reader = files::xlsx_reader(agent_settings::settings(cx).advanced.xlsx_reader);
        cx.spawn_in(window, async move |this, cx| {
            let task_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let loaded = files::load_workbook(&task_path, reader, &cancel);
                    // Dropped here, off the UI thread, so a cancelled workbook frees its memory.
                    (!cancel.load(Ordering::Relaxed)).then_some(loaded)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                let delivered = this.open_loads.finish(load);
                cx.notify();
                let result = match result {
                    Some(result) if delivered => result,
                    undelivered => {
                        if source == OpenSource::ReopenClosed {
                            this.documents.keep_reopenable(&path);
                        }
                        if let Some(result) = undelivered {
                            cx.background_executor()
                                .spawn(async move { drop(result) })
                                .detach();
                        }
                        return;
                    }
                };
                match result {
                    Ok(file) => {
                        this.remember_recent(&path, cx);
                        if let Some(open) = this.documents.find_by_path(&path) {
                            this.switch_to(open, window, cx);
                            return;
                        }
                        let FileLoad {
                            workbook,
                            unsupported,
                            read_only,
                            origin,
                            reader_fallback,
                            csv: _,
                        } = file;
                        let id = this.open_document(workbook, Some(path), unsupported, window, cx);
                        if let Some(document) = this.documents.get_mut(id) {
                            document.read_only = read_only;
                            document.origin = origin;
                        }
                        this.announce_opened(Some(started), Opened::Requested, cx);
                        if reader_fallback.is_some() {
                            this.notify(Severity::Info, t!("notice.fast_reader_fallback"), cx);
                        }
                    }
                    Err(failure) => this.notify_failure(open_failure(&path, &failure), cx),
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during open");
            }
        })
        .detach();
    }

    pub(crate) fn cancel_open(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let link = self.open_loads.newest_link();
        if !self.open_loads.cancel_newest() {
            return false;
        }
        if let Some(id) = link {
            self.documents.set_link_status(id, LinkStatus::NotLoaded);
            self.departure_load_finished(id, window, cx);
        }
        self.notify(Severity::Info, t!("notice.open_cancelled"), cx);
        cx.notify();
        true
    }

    fn kept_values_text(&self, opened: Opened) -> Option<String> {
        if opened == Opened::Woken {
            return None;
        }
        let workbook = self.documents.active()?.workbook()?;
        let sentences = [
            document::unknown_functions_notice(workbook.unknown_functions()),
            document::unparsed_formulas_notice(workbook.unparsed_formulas()),
            document::data_tables_notice(workbook.data_tables()),
        ];
        sentences
            .into_iter()
            .flatten()
            .reduce(|all, next| format!("{all} {next}"))
    }

    fn announce_kept_values(&mut self, opened: Opened, cx: &mut Context<Self>) {
        if let Some(text) = self.kept_values_text(opened) {
            self.notify(Severity::Info, text, cx);
        }
    }

    pub(super) fn announce_opened(
        &mut self,
        started: Option<Instant>,
        opened: Opened,
        cx: &mut Context<Self>,
    ) {
        let kept = self.kept_values_text(opened);
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        let announced = std::mem::replace(&mut document.announced, true);
        let kept = kept.filter(|_| !announced);
        let unshown = match document.workbook() {
            _ if document.read_only || announced => Vec::new(),
            Some(workbook) => workbook.unshown_unsupported(&document.unsupported),
            None => document.unsupported.clone(),
        };
        let warning = if document.read_only && !announced {
            Some(t!("notice.opened_read_only").to_string())
        } else if !unshown.is_empty() {
            let list = document::labels(&unshown);
            Some(t!("notice.opened_unsupported", list = list))
        } else if document.origin == FileOrigin::Internet && opened == Opened::Requested {
            Some(t!("notice.protected_view").to_string())
        } else {
            None
        };
        if let Some(warning) = warning {
            self.notify_until_open(Severity::Warning, with_time(warning, started), cx);
        } else if let Some(started) = started.filter(|_| kept.is_none()) {
            let text = t!("notice.opened_in", ms = started.elapsed().as_millis());
            self.notify(Severity::Info, text, cx);
        }
        if let Some(text) = kept {
            self.notify(Severity::Info, text, cx);
        }
    }

    pub(super) fn begin_load(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.documents.start_loading(id) else {
            return;
        };
        let name = self
            .documents
            .entry(id)
            .map(Entry::name)
            .unwrap_or_default();
        let label = t!("busy.opening", name = name);
        if link.kind.is_text() || link.kind.is_pdf() {
            let open = self.open_loads.start_for(link.kind, label);
            cx.notify();
            if link.kind.is_text() {
                self.begin_text_load(link, open, window, cx);
            } else {
                self.begin_pdf_load(link.id, window, cx);
            }
            return;
        }
        let (open, cancel) = self.open_loads.start_link_load(label, id);
        cx.notify();
        let started = Instant::now();
        let reader = files::xlsx_reader(agent_settings::settings(cx).advanced.xlsx_reader);
        cx.spawn_in(window, async move |this, cx| {
            let load = cx
                .background_executor()
                .spawn(async move {
                    let load = read_link(&link, reader, &cancel);
                    // Dropped here, off the UI thread, so a cancelled workbook frees its memory.
                    (!cancel.load(Ordering::Relaxed)).then_some(load).flatten()
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                let delivered = this.open_loads.finish(open);
                cx.notify();
                match arrival(load, delivered) {
                    Arrival::Discard(Some(load)) => {
                        cx.background_executor()
                            .spawn(async move { drop(load) })
                            .detach();
                    }
                    Arrival::Discard(None) => {}
                    Arrival::Deliver { load, spent_dump } => {
                        if let Some(dump) = spent_dump {
                            cx.background_executor()
                                .spawn(async move { recovery::remove(&dump) })
                                .detach();
                        }
                        this.finish_load(id, load, started, window, cx)
                    }
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during load");
            }
        })
        .detach();
    }

    pub(super) fn finish_load(
        &mut self,
        id: WorkbookId,
        load: LinkLoad,
        started: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.documents.entry(id).map(Entry::name) else {
            self.departure_load_finished(id, window, cx);
            return;
        };
        match load {
            LinkLoad::Loaded {
                file,
                provenance,
                copy,
                recovery_lost,
                dump_lost,
                file_changed,
                spent_dump: _,
            } => {
                if self.documents.shows_when_loaded(id) {
                    self.park_active(window, cx);
                }
                let outcome = self.documents.install(Loaded {
                    id,
                    workbook: file.workbook,
                    unsupported: file.unsupported,
                    read_only: file.read_only,
                    origin: file.origin,
                    provenance,
                    csv: file.csv,
                });
                // What another program wrote has not been told yet.
                if file_changed
                    && provenance == Provenance::File
                    && let Some(document) = self.documents.get_mut(id)
                {
                    document.announced = false;
                    document.rules_left_out_told = false;
                }
                self.refuse_orphaned_agent_change(window, cx);
                if let Some(copy) = copy {
                    self.adopt_recovery(id, copy, cx);
                }
                let path = self
                    .documents
                    .get(id)
                    .and_then(|document| document.path.clone());
                if let Some(path) = path {
                    self.remember_recent(&path, cx);
                }
                match outcome {
                    Installed::OnScreen => {
                        self.present_active(window, cx);
                        self.announce_loaded(
                            &name,
                            provenance,
                            recovery_lost,
                            dump_lost,
                            Some(started),
                            cx,
                        );
                    }
                    Installed::Background => {
                        if dump_lost {
                            let text = hibernation_lost_text(&name, provenance);
                            self.notify(Severity::Warning, text, cx);
                        }
                        cx.notify();
                    }
                    Installed::Gone => {}
                }
                if file_changed {
                    let text = match provenance {
                        Provenance::File => t!("notice.file_changed_while_unloaded", name = name),
                        Provenance::Dump | Provenance::Recovery => {
                            t!("notice.file_changed_while_hibernated", name = name)
                        }
                    };
                    self.notify(Severity::Warning, text, cx);
                }
            }
            LinkLoad::Missing => {
                self.documents.set_link_status(id, LinkStatus::Missing);
                let text = t!("notice.link_missing", name = name);
                self.notify_until_open(Severity::Warning, text, cx);
            }
            LinkLoad::Failed(message) => {
                self.documents.set_link_status(id, LinkStatus::NotLoaded);
                self.notify(
                    Severity::Error,
                    t!("notice.link_failed", name = name, message = message),
                    cx,
                );
            }
        }
        self.departure_load_finished(id, window, cx);
    }

    // The copy moves under this session's own name only once its workbook is in the list, and
    // the session file is rewritten right after, so no crash leaves the two disagreeing for long.
    pub(super) fn adopt_recovery(&mut self, id: WorkbookId, copy: PathBuf, cx: &mut Context<Self>) {
        let Some(directory) = self.recovery_dir.clone() else {
            return;
        };
        let target = recovery::document_file(&directory, id);
        let source = recovery::source_file(&directory, id);
        let shared = self.documents.get(id).map(Document::shared_workbook);
        cx.spawn(async move |this, cx| {
            let moved = cx
                .background_executor()
                .spawn(async move {
                    match shared {
                        Some(shared) => recovery::adopt_workbook(&copy, &target, &source, &shared),
                        None => recovery::adopt(&copy, &target),
                    }
                    .map_err(|error| (copy, error))
                })
                .await;
            let adopted = moved.is_ok();
            if let Err((copy, error)) = moved {
                tracing::warn!(?copy, %error, "could not adopt the recovery file");
            }
            let update = this.update(cx, |this, cx| {
                if adopted && let Some(document) = this.documents.get_mut(id) {
                    // A save that ran meanwhile removed the copy and the document no longer
                    // stands on it; a copy moved after that is replaced or removed by the next
                    // autosave.
                    if document.restored.is_some() || document.path.is_none() {
                        document.mark_recovery_adopted();
                    }
                }
                this.persist_session(cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while adopting a recovery file");
            }
        })
        .detach();
    }

    pub(super) fn announce_loaded(
        &mut self,
        name: &str,
        provenance: Provenance,
        recovery_lost: bool,
        dump_lost: bool,
        started: Option<Instant>,
        cx: &mut Context<Self>,
    ) {
        let opened = opened_as(provenance, dump_lost);
        if dump_lost {
            let text = hibernation_lost_text(name, provenance);
            self.notify(Severity::Warning, text, cx);
        } else if recovery_lost {
            let text = t!("notice.recovery_lost", name = name);
            self.notify(Severity::Warning, text, cx);
            self.announce_kept_values(opened, cx);
        } else {
            match provenance {
                Provenance::Recovery => {
                    let text = with_time(t!("notice.recovered", name = name).to_string(), started);
                    self.notify(Severity::Warning, text, cx);
                    self.announce_kept_values(opened, cx);
                }
                Provenance::File | Provenance::Dump => self.announce_opened(started, opened, cx),
            }
        }
    }

    // Whether each listed file still exists and how big it is, one background task per file so
    // a stalled share holds up only its own answer. Network and device paths are left alone
    // until the file is opened: asking about them can send credentials to a host the user has
    // not touched this session.
    pub(super) fn probe_links(&mut self, cx: &mut Context<Self>) {
        let probes: Vec<(WorkbookId, PathBuf)> = self
            .documents
            .entries()
            .filter_map(|entry| match entry {
                Entry::Link(link) => link
                    .path
                    .clone()
                    .filter(|path| !files::is_remote_or_device(path))
                    .map(|path| (link.id, path)),
                Entry::Loaded(_) | Entry::Text(_) | Entry::Pdf(_) | Entry::Notes(_) => None,
            })
            .collect();
        for (id, path) in probes {
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { std::fs::metadata(path) })
                    .await;
                let update = this.update(cx, |this, cx| {
                    let waiting = matches!(
                        this.documents.entry(id),
                        Some(Entry::Link(link)) if link.status == LinkStatus::NotLoaded
                    );
                    match result {
                        Ok(metadata) => this.documents.set_link_size(id, Some(metadata.len())),
                        Err(error) if waiting && error.kind() == std::io::ErrorKind::NotFound => {
                            this.documents.set_link_status(id, LinkStatus::Missing)
                        }
                        Err(_) => {}
                    }
                    cx.notify();
                });
                if let Err(error) = update {
                    tracing::debug!(%error, "workspace closed while probing a file");
                }
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use zenkai_agent::protected_view::FileOrigin;
    use zenkai_engine::{Engine, SaveTarget, Stamp, Workbook, XlsxReader};
    use zenkai_formats::{DateOrder, DecimalMark, Delimiter, Encoding, LineEnding, TextColumns};
    use zenkai_grid::ViewState;
    use zenkai_types::{CellPos, SheetId, SheetZoom, WorkbookId};

    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use super::{
        Arrival, LinkLoad, Opened, arrival, changed_while_out_of_memory, opened_as, read_link,
    };
    use crate::csv_options::{CsvBinding, CsvOptions};
    use crate::documents::Provenance;
    use crate::entry::{FileSeen, Hibernation, Link, LinkStatus, Rested};
    use crate::files::FileLoad;
    use crate::recovery;
    use crate::spaces::SpaceId;

    struct Setup {
        _dir: tempfile::TempDir,
        dump: PathBuf,
        copy: PathBuf,
        link: Link,
    }

    fn text(workbook: &Workbook) -> String {
        workbook.cell(SheetId(0), CellPos::default()).text
    }

    // A workbook with the edit "42" and an undo step, as a hibernated link with a dump and a
    // recovery copy that both hold the edit.
    fn hibernated() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), CellPos::default(), "42")
            .unwrap();
        let dump = dir.path().join("book.zkh");
        let copy = dir.path().join("copy.xlsx");
        let kept = book.hibernate(&dump).unwrap();
        recovery::write(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        let link = Link {
            id: WorkbookId(7),
            space: SpaceId(0),
            untitled: 1,
            path: None,
            recovery: Some(copy.clone()),
            dirty: true,
            read_only: false,
            unsupported: Vec::new(),
            copy_lacks: None,
            sheet: zenkai_types::SheetId(0),
            view: ViewState::default(),
            size: None,
            status: LinkStatus::NotLoaded,
            recovery_lost: false,
            origin: Some(FileOrigin::Local),
            kind: Default::default(),
            mode: Default::default(),
            csv: None,
            base: None,
            pdf: Default::default(),
            text_zoom: Default::default(),
            rested: Some(Box::new(Rested {
                file: FileSeen {
                    stamp: None,
                    at: SystemTime::now(),
                },
                hibernation: Some(Hibernation {
                    dump: dump.clone(),
                    kept,
                    restored: None,
                }),
                zooms: Vec::new(),
                announced: false,
                rules_left_out_told: false,
            })),
        };
        Setup {
            _dir: dir,
            dump,
            copy,
            link,
        }
    }

    fn damage(dump: &Path) {
        let mut bytes = std::fs::read(dump).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(dump, bytes).unwrap();
    }

    fn read(link: &Link) -> Option<LinkLoad> {
        read_link(link, XlsxReader::Fast, &Arc::default())
    }

    fn loaded(load: Option<LinkLoad>) -> (Box<FileLoad>, Provenance, bool) {
        match load.expect("the load was cancelled") {
            LinkLoad::Loaded {
                file,
                provenance,
                dump_lost,
                ..
            } => (file, provenance, dump_lost),
            LinkLoad::Missing => panic!("the link was reported missing"),
            LinkLoad::Failed(message) => panic!("the link failed to load: {message}"),
        }
    }

    #[test]
    fn a_hibernated_workbook_wakes_from_its_dump_with_its_history_and_names_the_dump_as_spent() {
        let setup = hibernated();
        let load = read(&setup.link);
        assert_eq!(
            load.as_ref().and_then(LinkLoad::spent_dump),
            Some(setup.dump.clone())
        );
        let (file, provenance, dump_lost) = loaded(load);
        assert_eq!(provenance, Provenance::Dump);
        assert!(!dump_lost);
        let mut workbook = file.workbook;
        assert_eq!(text(&workbook), "42");
        workbook.undo().unwrap();
        assert_eq!(text(&workbook), "");
        assert!(
            setup.dump.exists(),
            "the dump goes only once the result is delivered"
        );
        assert!(setup.copy.exists());
    }

    #[test]
    fn a_cancelled_wake_loads_nothing_and_leaves_the_dump_and_the_copy_alone() {
        let setup = hibernated();
        let cancel = Arc::new(AtomicBool::new(true));
        assert!(read_link(&setup.link, XlsxReader::Fast, &cancel).is_none());
        assert!(setup.dump.exists());
        assert!(setup.copy.exists());
        assert!(setup.link.dirty);
        assert!(
            setup
                .link
                .rested
                .as_ref()
                .is_some_and(|rested| rested.hibernation.is_some())
        );
        assert!(
            read(&setup.link).is_some(),
            "the link wakes on the next try"
        );
    }

    #[test]
    fn only_a_delivered_load_spends_its_dump() {
        let setup = hibernated();
        let mut loads = crate::open_loads::OpenLoads::default();

        let (cancelled, _) = loads.start_link_load("tab".into(), WorkbookId(7));
        loads.cancel_newest();
        let delivered = loads.finish(cancelled);
        assert!(matches!(
            arrival(read(&setup.link), delivered),
            Arrival::Discard(Some(_))
        ));

        let (running, _) = loads.start_link_load("tab".into(), WorkbookId(7));
        let delivered = loads.finish(running);
        match arrival(read(&setup.link), delivered) {
            Arrival::Deliver { spent_dump, .. } => assert_eq!(spent_dump, Some(setup.dump)),
            Arrival::Discard(_) => panic!("a delivered load was discarded"),
        }
    }

    #[test]
    fn a_cancelled_wake_from_the_recovery_copy_keeps_the_dump_too() {
        let setup = hibernated();
        damage(&setup.dump);
        let cancel = Arc::new(AtomicBool::new(true));
        assert!(read_link(&setup.link, XlsxReader::Fast, &cancel).is_none());
        assert!(setup.dump.exists());
        assert!(setup.copy.exists());
    }

    // A saved CSV document that is out of memory: nothing but its file and the choices it was
    // read with.
    fn csv_link(setup: &mut Setup, options: CsvOptions) -> PathBuf {
        let file = setup._dir.path().join("prices.csv");
        std::fs::write(&file, b"1,5;2\r\n").unwrap();
        setup.link.path = Some(file.clone());
        setup.link.recovery = None;
        setup.link.dirty = false;
        setup.link.rested = None;
        setup.link.csv = Some(CsvBinding::new(options));
        file
    }

    #[test]
    fn a_csv_link_reloads_through_the_csv_reader_with_the_choices_it_was_read_with() {
        let mut setup = hibernated();
        let options = CsvOptions {
            delimiter: Delimiter::Semicolon,
            encoding: Encoding::Utf8,
            line_ending: LineEnding::Crlf,
            decimal_mark: DecimalMark::Comma,
            date_order: DateOrder::MonthFirst,
            text: TextColumns::default(),
        };
        csv_link(&mut setup, options.clone());
        let (file, provenance, _) = loaded(read(&setup.link));
        assert_eq!(provenance, Provenance::File);
        assert_eq!(text(&file.workbook), "1.5");
        let csv = file.csv.expect("a CSV link loads as a CSV");
        assert_eq!(csv.options, options);
        assert!(!file.read_only);

        let as_text = CsvOptions {
            decimal_mark: DecimalMark::Dot,
            ..options
        };
        csv_link(&mut setup, as_text);
        let (file, _, _) = loaded(read(&setup.link));
        assert_eq!(text(&file.workbook), "1,5");
    }

    #[test]
    fn a_csv_document_restored_without_its_options_takes_them_from_the_file() {
        let mut setup = hibernated();
        let file = setup._dir.path().join("prices.csv");
        std::fs::write(&file, b"a;b\r\n1,5;2\r\n").unwrap();
        setup.link.path = Some(file);
        let (file, provenance, _) = loaded(read(&setup.link));
        assert_eq!(provenance, Provenance::Dump);
        let csv = file.csv.expect("the file shows how it was read");
        assert_eq!(csv.options.delimiter, Delimiter::Semicolon);
        assert_eq!(csv.options.line_ending, LineEnding::Crlf);
        assert_eq!(csv.options.decimal_mark, DecimalMark::Comma);
    }

    #[test]
    fn a_csv_document_restored_while_its_file_cannot_be_read_keeps_its_options_unknown() {
        let mut setup = hibernated();
        setup.link.path = Some(setup._dir.path().join("gone.csv"));
        let (file, provenance, _) = loaded(read(&setup.link));
        assert_eq!(provenance, Provenance::Dump);
        assert!(file.csv.is_none());
    }

    #[test]
    fn a_csv_link_whose_file_is_gone_is_reported_missing() {
        let mut setup = hibernated();
        let file = csv_link(&mut setup, CsvOptions::exported_as(Delimiter::Comma));
        std::fs::remove_file(file).unwrap();
        assert!(matches!(read(&setup.link), Some(LinkLoad::Missing)));
    }

    #[test]
    fn a_file_changed_while_a_workbook_was_hibernated_is_noticed_on_wake() {
        let mut setup = hibernated();
        let file = setup._dir.path().join("saved.xlsx");
        std::fs::write(&file, b"first").unwrap();
        setup.link.path = Some(file.clone());
        let stamp = Stamp::of(&file).unwrap();
        let hibernation = setup.link.rested.take().unwrap().hibernation;
        setup.link.rested = Some(Box::new(Rested {
            file: FileSeen {
                stamp: Some(stamp),
                at: SystemTime::now(),
            },
            hibernation,
            zooms: Vec::new(),
            announced: false,
            rules_left_out_told: false,
        }));
        let Some(LinkLoad::Loaded { file_changed, .. }) = read(&setup.link) else {
            panic!("the link did not load");
        };
        assert!(!file_changed);

        let mut setup = hibernated();
        std::fs::write(&file, b"second, longer").unwrap();
        setup.link.path = Some(file);
        let hibernation = setup.link.rested.take().unwrap().hibernation;
        setup.link.rested = Some(Box::new(Rested {
            file: FileSeen {
                stamp: Some(stamp),
                at: SystemTime::now(),
            },
            hibernation,
            zooms: Vec::new(),
            announced: false,
            rules_left_out_told: false,
        }));
        let Some(LinkLoad::Loaded {
            file_changed,
            provenance,
            ..
        }) = read(&setup.link)
        else {
            panic!("the link did not load");
        };
        assert_eq!(provenance, Provenance::Dump);
        assert!(file_changed);
    }

    #[test]
    fn a_dump_that_cannot_be_read_falls_back_to_the_recovery_copy_and_says_so() {
        for break_dump in [damage as fn(&Path), |dump| {
            std::fs::remove_file(dump).unwrap()
        }] {
            let setup = hibernated();
            break_dump(&setup.dump);
            let load = read(&setup.link);
            assert_eq!(
                load.as_ref().and_then(LinkLoad::spent_dump),
                Some(setup.dump.clone())
            );
            let (file, provenance, dump_lost) = loaded(load);
            assert_eq!(provenance, Provenance::Recovery);
            assert!(dump_lost);
            assert_eq!(text(&file.workbook), "42");
        }
    }

    // The copy is in a folder of the app, where its relative links lead nowhere.
    #[test]
    fn the_links_of_a_recovery_copy_are_those_of_its_file() {
        let mut setup = hibernated();
        let folder = setup._dir.path().join("x");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        let file = folder.join("from.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        let url = rust_xlsxwriter::Url::new("file:///Book.xlsx");
        book.add_worksheet().write_url(0, 0, url).unwrap();
        book.save(&file).unwrap();
        let book = zenkai_engine::open_xlsx(&file).unwrap().workbook;
        recovery::write(book.save_snapshot(&setup.copy, SaveTarget::Copy).unwrap()).unwrap();
        setup.link.path = Some(file);
        setup.link.rested = None;

        let (restored, provenance, _) = loaded(read(&setup.link));
        assert_eq!(provenance, Provenance::Recovery);
        let moved = folder.join("sub").join("to.xlsx");
        let snapshot = restored
            .workbook
            .save_snapshot(&moved, SaveTarget::Document);
        zenkai_engine::save_xlsx(snapshot.unwrap()).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&moved).unwrap()).unwrap();
        let mut links = archive
            .by_name("xl/worksheets/_rels/sheet1.xml.rels")
            .unwrap();
        let links = std::io::read_to_string(&mut links).unwrap();
        assert!(links.contains(r#"Target="../Book.xlsx""#), "{links}");
    }

    #[test]
    fn with_neither_the_dump_nor_the_copy_the_stale_file_is_never_shown() {
        let mut setup = hibernated();
        damage(&setup.dump);
        std::fs::remove_file(&setup.copy).unwrap();
        let file = setup._dir.path().join("saved.xlsx");
        let mut older = Workbook::new_empty().unwrap();
        older
            .set_input(SheetId(0), CellPos::default(), "old")
            .unwrap();
        recovery::write(older.save_snapshot(&file, SaveTarget::Copy).unwrap()).unwrap();
        setup.link.path = Some(file);
        assert!(matches!(read(&setup.link), Some(LinkLoad::Failed(_))));
        assert!(
            setup.dump.exists(),
            "the damaged dump is kept for another look"
        );
    }

    #[test]
    fn a_file_that_changed_while_the_workbook_was_out_of_memory_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, b"first").unwrap();
        let mut setup = hibernated();
        setup.link.path = Some(path.clone());
        let stamp = Stamp::of(&path).unwrap();
        setup.link.rested = Some(Box::new(Rested {
            file: FileSeen {
                stamp: Some(stamp),
                at: SystemTime::now(),
            },
            hibernation: None,
            zooms: Vec::new(),
            announced: false,
            rules_left_out_told: false,
        }));
        assert!(!changed_while_out_of_memory(&setup.link, &path));
        std::fs::write(&path, b"second, longer").unwrap();
        assert!(changed_while_out_of_memory(&setup.link, &path));
    }

    #[test]
    fn without_an_engine_stamp_a_file_of_another_time_counts_as_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, b"first").unwrap();
        let mut setup = hibernated();
        setup.link.rested = Some(Box::new(Rested {
            file: FileSeen {
                stamp: None,
                at: recovery::written_at(&path).unwrap(),
            },
            hibernation: None,
            zooms: Vec::new(),
            announced: false,
            rules_left_out_told: false,
        }));
        assert!(!changed_while_out_of_memory(&setup.link, &path));
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::fs::write(&path, b"second").unwrap();
        assert!(changed_while_out_of_memory(&setup.link, &path));
    }

    #[test]
    fn a_link_that_never_left_memory_has_nothing_to_compare() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, b"first").unwrap();
        let mut setup = hibernated();
        setup.link.rested = None;
        assert!(!changed_while_out_of_memory(&setup.link, &path));
    }

    fn write_file(path: &Path, content: &str) {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), CellPos::default(), content)
            .unwrap();
        recovery::write(book.save_snapshot(path, SaveTarget::Copy).unwrap()).unwrap();
    }

    // The hibernated workbook as the app puts a saved one to rest: its file holds "saved", and
    // there is no recovery copy.
    fn rested_saved() -> Setup {
        let mut setup = hibernated();
        let file = setup._dir.path().join("saved.xlsx");
        write_file(&file, "saved");
        std::fs::remove_file(&setup.copy).unwrap();
        let hibernation = setup.link.rested.take().unwrap().hibernation;
        setup.link.rested = Some(Box::new(Rested {
            file: FileSeen {
                stamp: Some(Stamp::of(&file).unwrap()),
                at: SystemTime::now(),
            },
            hibernation,
            zooms: Vec::new(),
            announced: false,
            rules_left_out_told: false,
        }));
        setup.link.path = Some(file);
        setup.link.recovery = None;
        setup.link.dirty = false;
        setup
    }

    #[test]
    fn a_saved_workbook_wakes_from_its_dump_with_its_history() {
        let setup = rested_saved();
        let (file, provenance, dump_lost) = loaded(read(&setup.link));
        assert_eq!(provenance, Provenance::Dump);
        assert!(!dump_lost);
        let mut workbook = file.workbook;
        assert_eq!(text(&workbook), "42");
        workbook.undo().unwrap();
        assert_eq!(text(&workbook), "");
    }

    #[test]
    fn a_rested_workbook_comes_back_at_its_zoom_unless_its_file_changed() {
        let zoom = SheetZoom::new(65).unwrap();
        let rested = || {
            let mut setup = rested_saved();
            let rested = setup.link.rested.as_mut().unwrap();
            rested.hibernation = None;
            rested.zooms = vec![zoom];
            setup
        };
        let setup = rested();
        let (file, provenance, _) = loaded(read(&setup.link));
        assert_eq!(provenance, Provenance::File);
        assert_eq!(file.workbook.zoom(SheetId(0)), zoom);

        let setup = rested();
        write_file(setup.link.path.as_ref().unwrap(), "changed elsewhere");
        let (file, _, _) = loaded(read(&setup.link));
        assert_eq!(file.workbook.zoom(SheetId(0)), SheetZoom::default());
    }

    #[test]
    fn a_saved_workbook_whose_dump_is_lost_loads_its_file_and_says_so() {
        let setup = rested_saved();
        damage(&setup.dump);
        let load = read(&setup.link);
        assert_eq!(
            load.as_ref().and_then(LinkLoad::spent_dump),
            Some(setup.dump.clone())
        );
        let (file, provenance, dump_lost) = loaded(load);
        assert_eq!(provenance, Provenance::File);
        assert!(dump_lost);
        assert_eq!(text(&file.workbook), "saved");
    }

    #[test]
    fn a_saved_workbook_whose_file_changed_while_it_rested_loads_the_file_not_the_dump() {
        let setup = rested_saved();
        write_file(setup.link.path.as_ref().unwrap(), "changed elsewhere");
        let load = read(&setup.link);
        assert_eq!(
            load.as_ref().and_then(LinkLoad::spent_dump),
            Some(setup.dump.clone())
        );
        let Some(LinkLoad::Loaded {
            file,
            provenance,
            file_changed,
            dump_lost,
            ..
        }) = load
        else {
            panic!("the link did not load");
        };
        assert_eq!(provenance, Provenance::File);
        assert!(file_changed);
        assert!(!dump_lost);
        assert_eq!(text(&file.workbook), "changed elsewhere");
    }

    #[test]
    fn only_a_workbook_read_for_the_first_time_is_news() {
        assert_eq!(opened_as(Provenance::File, false), Opened::Lazy);
        assert_eq!(opened_as(Provenance::Recovery, false), Opened::Lazy);
        assert_eq!(opened_as(Provenance::Dump, false), Opened::Woken);
        assert_eq!(opened_as(Provenance::File, true), Opened::Woken);
        assert_eq!(opened_as(Provenance::Recovery, true), Opened::Woken);
    }
}
