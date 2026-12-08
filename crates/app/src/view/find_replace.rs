use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};
use crate::find::{
    self, Busy, Cancelled, Direction, FindResults, Found, Job, Leftover, Message, Mode,
    ReplaceKind, ReplaceSlot, Replaced, Replacing, Running, Search,
};

enum Ready {
    Go(Search, Found),
    Refused(&'static str),
    // No query, not in Replace mode or a job still running: the buttons are disabled.
    Quiet,
}

impl Workspace {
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
        let replace = move |workbook: &mut Workbook| {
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
        let replace = move |workbook: &mut Workbook| {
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
        replace: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static,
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
            // Every queued edit of a batch runs, so an empty slot means this one never did.
            None => Replaced::Failed(Leftover::Nothing),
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
            Replaced::Failed(leftover) => {
                bar.message = Message::ReplaceFailed;
                leftover == Leftover::Unknown
            }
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
}
