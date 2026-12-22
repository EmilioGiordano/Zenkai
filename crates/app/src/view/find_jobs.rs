use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};
use crate::document;
use crate::find::{
    self, Busy, Cancelled, Direction, FindResults, Found, Job, Matcher, Matches, Message,
    ResultList, ResultRow, Running, Scope, Search,
};

// A search or replace shorter than this shows nothing in the bar.
const BUSY_AFTER: Duration = Duration::from_millis(300);

impl Workspace {
    // What Find Next, Replace and Replace All act on now. After a step the selection is the
    // match alone; while it still is, the scope stays the one the search ran over, so a search
    // inside a selection keeps to it. Changing an option drops the results, and with them
    // that scope.
    pub(super) fn find_search(&self, cx: &App) -> Option<Search> {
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
                results.current() == Some(from)
                    && areas.len() == 1
                    && selection.active == selection.corner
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
            language: zenkai_i18n::active().language(),
        })
    }

    pub(super) fn active_cell(&self, cx: &App) -> Option<Found> {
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
        self.find_step_or_say(direction, Message::NotFound, window, cx);
    }

    // `missing` is what the bar says when nothing matches: Replace says nothing was replaced.
    pub(super) fn find_step_or_say(
        &mut self,
        direction: Direction,
        missing: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((search, from)) = self.ready_to_find(cx) else {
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
            None => self.run_find_search(
                Step {
                    search,
                    goal: Goal::Step(direction),
                    from,
                    missing,
                },
                window,
                cx,
            ),
        }
    }

    fn ready_to_find(&self, cx: &App) -> Option<(Search, Found)> {
        if self
            .find_bar()
            .is_none_or(|bar| bar.job.running().is_some())
        {
            return None;
        }
        Some((self.find_search(cx)?, self.active_cell(cx)?))
    }

    // Find All searches again even with a list open, and replaces it.
    pub(super) fn find_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((search, from)) = self.ready_to_find(cx) else {
            return;
        };
        let step = Step {
            search,
            goal: Goal::All,
            from,
            missing: Message::NotFound,
        };
        self.run_find_search(step, window, cx);
    }

    fn run_goal(
        &mut self,
        goal: Goal,
        missing: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match goal {
            Goal::Step(direction) => self.find_step_or_say(direction, missing, window, cx),
            Goal::All => self.find_all(window, cx),
        }
    }

    fn run_find_search(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let (id, edit_count) = (document.id, document.edit_count());
        let book = SharedString::from(document.name());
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
            let (task_search, task_cancel) = (step.search.clone(), Arc::clone(&cancel));
            let goal = step.goal;
            let found = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    let matches = find::search(&workbook, &task_search, &task_cancel)?;
                    let rows = match goal {
                        Goal::All => {
                            Some(find::result_rows(&workbook, &matches.found, &task_cancel)?)
                        }
                        Goal::Step(_) => None,
                    };
                    Ok((matches, rows))
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                let searched = Searched {
                    id,
                    edit_count,
                    book,
                    step,
                    found,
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
        let current = document.edit_count() == searched.edit_count;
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
        let step = searched.step;
        let (goal, missing) = (step.goal, step.missing);
        let cancelled = searched.found.is_err();
        let landed = match searched.found {
            Err(Cancelled) => {
                bar.message = Message::SearchCancelled;
                None
            }
            Ok(_) if !current => {
                bar.results = None;
                None
            }
            Ok((matches, _)) if matches.found.is_empty() => {
                bar.results = None;
                bar.message = missing;
                None
            }
            Ok((matches, rows)) => {
                let list = rows.map(|rows| ResultList {
                    book: searched.book,
                    rows,
                    scroll: UniformListScrollHandle::new(),
                });
                let mut results = FindResults {
                    search: step.search,
                    matches: matches.found,
                    more: matches.more,
                    current: 0,
                    list,
                };
                let landed = match goal {
                    Goal::Step(direction) => results.step_from(step.from, direction),
                    Goal::All => results.current(),
                };
                bar.results = Some(results);
                landed
            }
        };
        if !shown {
            cx.notify();
            return;
        }
        if let Some(found) = landed {
            self.land_on_match(found, window, cx);
        }
        if busy_was_shown || cancelled {
            self.return_to_find_field(window, cx);
        }
        // The workbook changed while it was read: what was found describes cells gone, so the
        // step runs again on the cells as they are now.
        if !current && !cancelled {
            self.run_goal(goal, missing, window, cx);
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
        if let Some(results) = self.find_bar().and_then(|bar| bar.results.as_ref())
            && let Some(list) = &results.list
        {
            list.scroll
                .scroll_to_item(results.current, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn show_find_busy_later(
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

#[derive(Clone, Copy)]
enum Goal {
    Step(Direction),
    All,
}

struct Step {
    search: Search,
    goal: Goal,
    from: Found,
    missing: Message,
}

struct Searched {
    id: WorkbookId,
    edit_count: u64,
    book: SharedString,
    step: Step,
    found: Result<(Matches, Option<Vec<ResultRow>>), Cancelled>,
}
