use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document;
use crate::job_pill::LongJob;
use crate::region;

// A used area this small is scanned in less than a frame, so the answer is instant.
const IN_PLACE_USED_CELLS: u64 = 100_000;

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
    // Reads the active sheet in place when it is small and on the worker when it is not,
    // then hands the answer on only if the document and the selection are as they were.
    pub(super) fn read_sheet_then<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        read: impl FnOnce(&Workbook, SheetId) -> Result<T, EngineError> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheet = document.sheet;
        let origin = Origin::of(document, self.grid.read(cx).selection());
        let Some(workbook) = document.workbook() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let used = workbook.used_end(sheet);
        let used_cells = (u64::from(used.row.get()) + 1) * (u64::from(used.col.get()) + 1);
        self.region_requests += 1;
        let request = self.region_requests;
        if used_cells <= IN_PLACE_USED_CELLS {
            let value = read(&workbook, sheet);
            drop(workbook);
            self.finish_read(request, origin, value, then, window, cx);
            return;
        }
        drop(workbook);
        let Some(shared) = self.documents.active().and_then(|doc| doc.begin_read()) else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.start_long_job(LongJob::FindingData, cx);
        cx.spawn_in(window, async move |this, cx| {
            let value = cx
                .background_executor()
                .spawn(async move { read(&document::read_shared(&shared), sheet) })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.end_long_job(LongJob::FindingData, cx);
                this.finish_read(request, origin, value, then, window, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during a sheet read");
            }
        })
        .detach();
    }

    fn finish_read<T>(
        &mut self,
        request: u64,
        origin: Origin,
        value: Result<T, EngineError>,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if request != self.region_requests {
            return;
        }
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document))
            && self.grid.read(cx).selection() == origin.before;
        if !current {
            self.notify(Severity::Warning, t!("region.stale"), cx);
            return;
        }
        match value {
            Ok(value) => then(self, value, window, cx),
            Err(error) => self.notify(Severity::Error, error.to_string(), cx),
        }
    }

    // Selects the whole current region of the active cell, or refuses it as a whole.
    pub(super) fn select_current_region_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Range, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let active = self.grid.read(cx).selection().active;
        self.read_sheet_then(
            window,
            cx,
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

    pub(super) fn select_current_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_current_region_then(window, cx, |_, _, _, _| {});
    }
}
