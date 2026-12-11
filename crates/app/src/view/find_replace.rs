use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};
use crate::find::{
    self, Busy, Cancelled, Direction, FindResults, Found, Job, Leftover, Message, Mode,
    ReplaceKind, ReplaceSlot, Replaced, Replacing, Rewrite, Running, Search,
};

enum Ready {
    Go(Search, Found),
    Refused(&'static str),
    // No query, not in Replace mode or a job still running: the buttons are disabled.
    Quiet,
}

type ReplaceJob =
    Box<dyn FnOnce(&mut Workbook, &AtomicBool) -> (Replaced, Result<(), EngineError>) + Send>;

impl Workspace {
    // Replace (one) is Excel's two-phase button: an active cell that does not match is only
    // moved on from; one that matches has every occurrence replaced, then the next is selected.
    pub(super) fn replace_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((search, from)) = self.ready_to_replace(cx) else {
            return;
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
        let rewrite = if search.scope.covers(from.pos) {
            search.matcher.rewrite(&input, &with)
        } else {
            Rewrite::Unchanged
        };
        let text = match rewrite {
            Rewrite::Text(text) => text,
            Rewrite::Unchanged => {
                self.find_step_or_say(Direction::Next, Message::NothingToReplace, window, cx);
                return;
            }
            Rewrite::TooLong => {
                if let Some(bar) = self.find_bar_mut() {
                    bar.message = Message::Replaced {
                        cells: 0,
                        skipped: 1,
                    };
                }
                cx.notify();
                return;
            }
        };
        let task_search = search.clone();
        let job: ReplaceJob = Box::new(move |workbook, cancel| {
            let replaced = find::replace_one(workbook, from, &text, &task_search, cancel);
            (replaced, Ok(()))
        });
        self.start_replace(ReplaceKind::One(from), search, job, window, cx);
    }

    pub(super) fn replace_all_matches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((search, _)) = self.ready_to_replace(cx) else {
            return;
        };
        let Some(with) = self
            .find_bar()
            .map(|bar| bar.replace.read(cx).value().to_string())
        else {
            return;
        };
        let task_search = search.clone();
        let job: ReplaceJob = Box::new(move |workbook, cancel| {
            find::replace_all(
                workbook,
                &task_search.matcher,
                &with,
                &task_search.scope,
                cancel,
            )
        });
        self.start_replace(ReplaceKind::All, search, job, window, cx);
    }

    // The search and the cell a replace starts from, or None after saying why not.
    fn ready_to_replace(&mut self, cx: &mut Context<Self>) -> Option<(Search, Found)> {
        match self.replace_readiness(cx) {
            Ready::Go(search, from) => Some((search, from)),
            Ready::Refused(notice) => {
                self.notify(Severity::Warning, notice, cx);
                None
            }
            Ready::Quiet => None,
        }
    }

    fn replace_readiness(&self, cx: &App) -> Ready {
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

    // The replace runs as an edit batch of its own, quiet: the bar is its only busy sign.
    fn start_replace(
        &mut self,
        kind: ReplaceKind,
        search: Search,
        job: ReplaceJob,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let (id, mark) = (document.id, document.edit_mark());
        let slot = ReplaceSlot::default();
        let running = Running::started();
        let (task_slot, cancel) = (slot.clone(), Arc::clone(&running.cancel));
        let task_cancel = Arc::clone(&cancel);
        let edit = move |workbook: &mut Workbook| {
            let (replaced, result) = job(workbook, &task_cancel);
            task_slot.fill(replaced);
            result
        };
        self.quiet_next_batch = true;
        let queued = self.edit(window, cx, edit);
        self.quiet_next_batch = false;
        if !queued {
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
        let cancelled = matches!(outcome, Replaced::Cancelled);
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
                    Ok(matches) if matches.found.is_empty() => {
                        bar.results = None;
                        bar.message = Message::NothingToReplace;
                    }
                    Ok(matches) => {
                        let mut results = FindResults {
                            search: replacing.search,
                            matches: matches.found,
                            more: matches.more,
                            current: 0,
                            list: None,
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
        let refocus =
            running.busy == Busy::Shown || replacing.kind == ReplaceKind::All || cancelled;
        if landed.is_some() || refocus {
            self.after_replace_in_window(id, replacing.window, landed, refocus, cx);
        }
        cx.notify();
    }

    // Runs a frame later, so it checks again that the workbook replaced in is still the one shown.
    fn after_replace_in_window(
        &mut self,
        id: WorkbookId,
        window: AnyWindowHandle,
        landed: Option<Found>,
        refocus: bool,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let done = window.update(cx, |_, window, cx| {
                this.update(cx, |this, cx| {
                    if this.documents.active_id() != Some(id) {
                        return;
                    }
                    if let Some(found) = landed {
                        this.land_on_match(found, window, cx);
                    }
                    if refocus {
                        this.return_to_find_field(window, cx);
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
