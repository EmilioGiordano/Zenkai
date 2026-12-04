use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document;
use crate::job_pill::LongJob;
use crate::region;

pub(super) const IN_PLACE_USED_CELLS: u64 = 100_000;

pub(super) enum Verdict {
    Go,
    Quiet,
    Say(String),
}

pub(super) type Check = fn(&Workspace, &App) -> Verdict;

struct Started {
    request: u64,
    origin: Origin,
    check: Check,
}

pub(super) fn region_around(
    workbook: &Workbook,
    sheet: SheetId,
    active: CellPos,
) -> Result<Option<Range>, EngineError> {
    let contents = workbook.contents(sheet)?;
    Ok(region::used_region(
        active,
        workbook.used_end(sheet),
        |pos| contents(pos).is_filled(),
    ))
}

impl Workspace {
    pub(super) fn read_sheet_then<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        check: Check,
        read: impl FnOnce(&Workbook, SheetId) -> Result<T, EngineError> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.prompts.blocks_input() || self.user_is_editing(cx) || !self.may_go(check, cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let sheet = document.sheet;
        let origin = Origin::of(document, self.grid.read(cx).selection());
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let Some(workbook) = document.workbook() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let used = workbook.used_end(sheet);
        let used_cells = (u64::from(used.row.get()) + 1) * (u64::from(used.col.get()) + 1);
        self.region_requests += 1;
        let started = Started {
            request: self.region_requests,
            origin,
            check,
        };
        if used_cells <= IN_PLACE_USED_CELLS {
            let value = read(&workbook, sheet);
            drop(workbook);
            self.finish_read(started, value, then, window, cx);
            return;
        }
        drop(workbook);
        self.start_long_job(LongJob::FindingData, cx);
        cx.spawn_in(window, async move |this, cx| {
            let value = cx
                .background_executor()
                .spawn(async move { read(&document::read_shared(&shared), sheet) })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.end_long_job(LongJob::FindingData, cx);
                this.finish_read(started, value, then, window, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during a sheet read");
            }
        })
        .detach();
    }

    fn may_go(&mut self, check: Check, cx: &mut Context<Self>) -> bool {
        match check(self, cx) {
            Verdict::Go => true,
            Verdict::Quiet => false,
            Verdict::Say(text) => {
                self.notify(Severity::Warning, text, cx);
                false
            }
        }
    }

    fn finish_read<T>(
        &mut self,
        started: Started,
        value: Result<T, EngineError>,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if started.request != self.region_requests {
            return;
        }
        let sheet_unchanged = self
            .documents
            .sheet_on_screen()
            .is_some_and(|document| started.origin.is_current(document))
            && !self.prompts.blocks_input()
            && !self.user_is_editing(cx);
        if !sheet_unchanged {
            self.notify(Severity::Warning, t!("region.stale"), cx);
            return;
        }
        if self.grid.read(cx).selection() != started.origin.before
            || !self.may_go(started.check, cx)
        {
            return;
        }
        match value {
            Ok(value) => then(self, value, window, cx),
            Err(error) => self.notify(Severity::Error, error.to_string(), cx),
        }
    }

    pub(super) fn select_current_region_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        check: Check,
        then: impl FnOnce(&mut Self, Range, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let active = self.grid.read(cx).selection().active;
        self.read_sheet_then(
            window,
            cx,
            check,
            move |workbook, sheet| region_around(workbook, sheet, active),
            move |this, region, window, cx| {
                let Some(region) = region else {
                    this.notify(Severity::Warning, t!("region.too_scattered"), cx);
                    return;
                };
                this.grid
                    .update(cx, |grid, cx| grid.select(region.start, region.end, cx));
                then(this, region, window, cx);
            },
        );
    }
}

pub(super) fn any_time(_: &Workspace, _: &App) -> Verdict {
    Verdict::Go
}
