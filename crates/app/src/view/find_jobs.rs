use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gpui_kit::*;
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};
use crate::document;
use crate::find::{
    self, Busy, Cancelled, Direction, FindResults, Found, Job, Matcher, Message, Mode, ReplaceKind,
    ReplaceSlot, Replaced, Replacing, Running, Scope, Search,
};

// A search or replace shorter than this shows nothing in the bar.
const BUSY_AFTER: Duration = Duration::from_millis(300);

enum Ready {
    Go(Search, Found),
    Refused(&'static str),
    // No query, not in Replace mode or a job still running: the buttons are disabled.
    Quiet,
}

impl Workspace {
    // What Find Next, Replace and Replace All act on now. After a step the selection is the
    // match alone; while it still is, the scope stays the one the search ran over, so a search
    // inside a selection keeps to it.
    fn find_search(&self, cx: &App) -> Option<Search> {
        let document = self.documents.active()?;
        let bar = document.find.as_ref()?;
        let grid = self.grid.read(cx);
        let areas = grid.selected_areas();
        let selection = grid.selection();
        let from = Found {
            sheet: document.sheet,
            pos: selection.active,
        };
        let landed = bar
            .results
            .as_ref()
            .filter(|results| {
                results.current() == Some(from) && selection.active == selection.corner
            })
            .map(|results| results.search.scope.clone());
        let scope = landed.unwrap_or_else(|| {
            Scope::new(bar.options.within, document.sheet, &document.sheets, &areas)
        });
        let query = bar.input.read(cx).value();
        Some(Search {
            matcher: Matcher::new(&query, bar.options.case, bar.options.extent)?,
            look_in: bar.options.look_in_for(bar.mode),
            order: bar.options.order,
            scope,
        })
    }

    fn active_cell(&self, cx: &App) -> Option<Found> {
        Some(Found {
            sheet: self.documents.active()?.sheet,
            pos: self.grid.read(cx).selection().active,
        })
    }

    pub(super) fn find_step(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .find_bar()
            .is_none_or(|bar| bar.job.running().is_some())
        {
            return;
        }
        let (Some(search), Some(from)) = (self.find_search(cx), self.active_cell(cx)) else {
            return;
        };
        let reused = self.find_bar_mut().and_then(|bar| {
            let results = bar
                .results
                .as_mut()
                .filter(|results| results.search == search)?;
            bar.message = Message::None;
            results.step_from(from, direction)
        });
        match reused {
            Some(found) => {
                self.land_on_match(found, window, cx);
                cx.notify();
            }
            None => self.run_find_search(search, direction, from, window, cx),
        }
    }

    fn run_find_search(
        &mut self,
        search: Search,
        direction: Direction,
        from: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let (id, generation) = (document.id, document.generation());
        let Some(bar) = document.find.as_mut() else {
            return;
        };
        let running = Running::started();
        let cancel = Arc::clone(&running.cancel);
        bar.job = Job::Searching(running);
        bar.message = Message::None;
        self.show_find_busy_later(id, &cancel, window, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (task_search, task_cancel) = (search.clone(), Arc::clone(&cancel));
            let found = cx
                .background_executor()
                .spawn(async move {
                    find::search(&document::read_shared(&shared), &task_search, &task_cancel)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                let searched = Searched {
                    id,
                    generation,
                    search,
                    found,
                    from,
                    direction,
                };
                this.finish_find_search(searched, &cancel, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during search");
            }
        })
        .detach();
    }

    fn finish_find_search(
        &mut self,
        searched: Searched,
        cancel: &Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.documents.active_id() == Some(searched.id);
        let Some(document) = self.documents.get_mut(searched.id) else {
            return;
        };
        let current = document.is_current(searched.generation);
        let Some(bar) = document.find.as_mut() else {
            return;
        };
        let Job::Searching(running) = &bar.job else {
            return;
        };
        if !Arc::ptr_eq(&running.cancel, cancel) {
            return;
        }
        let busy_was_shown = running.busy == Busy::Shown;
        bar.job = Job::Idle;
        let landed = match searched.found {
            Err(Cancelled) => {
                bar.message = Message::SearchCancelled;
                None
            }
            // The workbook changed while it was read: what was found describes cells gone.
            Ok(_) if !current => None,
            Ok(matches) if matches.is_empty() => {
                bar.results = None;
                bar.message = Message::NotFound;
                None
            }
            Ok(matches) => {
                let mut results = FindResults {
                    search: searched.search,
                    matches,
                    current: 0,
                };
                let landed = results.step_from(searched.from, searched.direction);
                bar.results = Some(results);
                landed
            }
        };
        if let Some(found) = landed.filter(|_| shown) {
            self.land_on_match(found, window, cx);
        }
        if busy_was_shown && shown {
            self.focus_find_field(window, cx);
        }
        cx.notify();
    }

    // Selects the match, switching sheet for a Workbook search. A sheet switch drops the
    // results and moves the focus to the grid; both are put back.
    pub(super) fn land_on_match(
        &mut self,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        if found.sheet != document.sheet {
            let focused = window.focused(cx);
            let results = self.find_bar_mut().and_then(|bar| bar.results.take());
            let switched = self.show_sheet(found.sheet, window, cx);
            if let Some(bar) = self.find_bar_mut() {
                bar.results = results;
            }
            if let Some(focused) = focused {
                window.focus(&focused, cx);
            }
            if !switched {
                return;
            }
        }
        self.grid
            .update(cx, |grid, cx| grid.select(found.pos, found.pos, cx));
    }

    // Replace (one) is Excel's two-phase button: an active cell that does not match is only
    // moved on from; one that matches has every occurrence replaced, then the next is selected.
    pub(super) fn replace_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (search, from) = match self.ready_to_replace(cx) {
            Ready::Go(search, from) => (search, from),
            Ready::Refused(notice) => {
                self.notify(Severity::Warning, notice, cx);
                return;
            }
            Ready::Quiet => return,
        };
        let Some((document, bar)) = self
            .documents
            .active()
            .and_then(|document| Some((document, document.find.as_ref()?)))
        else {
            return;
        };
        let with = bar.replace.read(cx).value().to_string();
        let Some(workbook) = document.workbook() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let input = workbook.input(from.sheet, from.pos);
        drop(workbook);
        let replaced = search
            .scope
            .covers(from.pos)
            .then(|| search.matcher.replaced(&input, &with))
            .flatten();
        let Some(text) = replaced else {
            self.find_step(Direction::Next, window, cx);
            return;
        };
        let slot = ReplaceSlot::default();
        let running = Running::started();
        let (task_slot, task_cancel, task_search) =
            (slot.clone(), Arc::clone(&running.cancel), search.clone());
        let replace = move |workbook: &mut zenkai_engine::Workbook| {
            task_slot.fill(find::replace_one(
                workbook,
                from,
                &text,
                &task_search,
                &task_cancel,
            ));
            Ok(())
        };
        self.start_replace(
            ReplaceKind::One(from),
            search,
            (slot, running),
            replace,
            window,
            cx,
        );
    }

    pub(super) fn replace_all_matches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = match self.ready_to_replace(cx) {
            Ready::Go(search, _) => search,
            Ready::Refused(notice) => {
                self.notify(Severity::Warning, notice, cx);
                return;
            }
            Ready::Quiet => return,
        };
        let Some(with) = self
            .find_bar()
            .map(|bar| bar.replace.read(cx).value().to_string())
        else {
            return;
        };
        let slot = ReplaceSlot::default();
        let running = Running::started();
        let (task_slot, task_cancel, task_search) =
            (slot.clone(), Arc::clone(&running.cancel), search.clone());
        let replace = move |workbook: &mut zenkai_engine::Workbook| {
            let (replaced, result) = find::replace_all(
                workbook,
                &task_search.matcher,
                &with,
                &task_search.scope,
                &task_cancel,
            );
            task_slot.fill(replaced);
            result
        };
        self.start_replace(
            ReplaceKind::All,
            search,
            (slot, running),
            replace,
            window,
            cx,
        );
    }

    fn ready_to_replace(&self, cx: &App) -> Ready {
        let Some(document) = self.documents.active() else {
            return Ready::Quiet;
        };
        if document.read_only {
            return Ready::Refused(t!("notice.read_only_refused"));
        }
        if document.has_pending() {
            return Ready::Refused(t!("notice.still_calculating"));
        }
        let idle = document
            .find
            .as_ref()
            .is_some_and(|bar| bar.mode == Mode::Replace && bar.job.running().is_none());
        match (idle, self.find_search(cx), self.active_cell(cx)) {
            (true, Some(search), Some(from)) => Ready::Go(search, from),
            _ => Ready::Quiet,
        }
    }

    fn start_replace(
        &mut self,
        kind: ReplaceKind,
        search: Search,
        (slot, running): (ReplaceSlot, Running),
        replace: impl FnOnce(&mut zenkai_engine::Workbook) -> Result<(), zenkai_engine::EngineError>
        + Send
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let (id, mark) = (document.id, document.edit_mark());
        let cancel = Arc::clone(&running.cancel);
        if !self.edit(window, cx, replace) {
            return;
        }
        let Some(bar) = self
            .documents
            .get_mut(id)
            .and_then(|document| document.find.as_mut())
        else {
            return;
        };
        bar.message = Message::None;
        bar.job = Job::Replacing(
            running,
            Box::new(Replacing {
                kind,
                search,
                slot,
                mark,
                window: window.window_handle(),
            }),
        );
        self.show_find_busy_later(id, &cancel, window, cx);
        cx.notify();
    }

    // Runs after every edit batch of the document: a replace that ran in it reports here.
    pub(super) fn finish_find_replace(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        let queued = document.has_pending();
        let Some(bar) = document.find.as_mut() else {
            return;
        };
        let Job::Replacing(_, replacing) = &bar.job else {
            return;
        };
        let outcome = match replacing.slot.take() {
            Some(outcome) => outcome,
            None if queued => return,
            None => Replaced::Failed,
        };
        let Job::Replacing(running, replacing) = std::mem::replace(&mut bar.job, Job::Idle) else {
            return;
        };
        let replacing = *replacing;
        let mut refused = None;
        let mut landed = None;
        let wrote = match outcome {
            Replaced::All { cells, skipped } => {
                bar.message = Message::Replaced { cells, skipped };
                cells > 0
            }
            Replaced::NothingToReplace => {
                bar.message = Message::NothingToReplace;
                false
            }
            Replaced::TooMany { count } => {
                bar.message = Message::TooMany { count };
                false
            }
            Replaced::Cancelled => {
                bar.message = Message::ReplaceCancelled;
                false
            }
            Replaced::Failed => true,
            Replaced::One {
                refused: error,
                next,
            } => {
                let wrote = error.is_none();
                refused = error;
                match next {
                    Err(Cancelled) => bar.message = Message::SearchCancelled,
                    Ok(matches) if matches.is_empty() => {
                        bar.results = None;
                        bar.message = Message::NothingToReplace;
                    }
                    Ok(matches) => {
                        let mut results = FindResults {
                            search: replacing.search,
                            matches,
                            current: 0,
                        };
                        if let ReplaceKind::One(from) = replacing.kind {
                            landed = results.step_from(from, Direction::Next);
                        }
                        bar.results = Some(results);
                    }
                }
                wrote
            }
        };
        if !wrote && document.forget_unchanged_edit(replacing.mark) {
            self.retitle = true;
        }
        if let Some(error) = refused {
            self.notify_edit_error(&error, cx);
        }
        let refocus = running.busy == Busy::Shown || replacing.kind == ReplaceKind::All;
        if self.documents.active_id() == Some(id) && (landed.is_some() || refocus) {
            self.after_replace_in_window(replacing.window, landed, refocus, cx);
        }
        cx.notify();
    }

    fn after_replace_in_window(
        &mut self,
        window: AnyWindowHandle,
        landed: Option<Found>,
        refocus: bool,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let done = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    if let Some(found) = landed {
                        this.land_on_match(found, window, cx);
                    }
                    if refocus {
                        this.focus_find_field(window, cx);
                    }
                })
            });
            if let Err(error) = done.and_then(|updated| updated) {
                tracing::debug!(%error, "the window closed before the replace ended");
            }
        })
        .detach();
    }

    // The batch the replace was queued in belongs to a replaced document: nothing reports.
    pub(super) fn abandon_find_replace(&mut self, id: WorkbookId) {
        if let Some(bar) = self
            .documents
            .get_mut(id)
            .and_then(|document| document.find.as_mut())
            && matches!(bar.job, Job::Replacing(..))
        {
            bar.job = Job::Idle;
        }
    }

    fn show_find_busy_later(
        &mut self,
        id: WorkbookId,
        cancel: &Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancel = Arc::clone(cancel);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(BUSY_AFTER).await;
            let update = this.update_in(cx, |this, window, cx| {
                this.show_find_busy(id, &cancel, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the find bar showed busy");
            }
        })
        .detach();
    }

    // The fields and buttons lock and Cancel takes the place of Close, with the focus.
    fn show_find_busy(
        &mut self,
        id: WorkbookId,
        cancel: &Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.documents.active_id() == Some(id);
        let Some(bar) = self
            .documents
            .get_mut(id)
            .and_then(|document| document.find.as_mut())
        else {
            return;
        };
        let Some(running) = bar
            .job
            .running_mut()
            .filter(|running| Arc::ptr_eq(&running.cancel, cancel))
        else {
            return;
        };
        running.busy = Busy::Shown;
        bar.open_list = None;
        if shown {
            window.focus(&bar.focus.close, cx);
        }
        cx.notify();
    }
}

struct Searched {
    id: WorkbookId,
    generation: u64,
    search: Search,
    found: Result<Vec<Found>, Cancelled>,
    from: Found,
    direction: Direction,
}
