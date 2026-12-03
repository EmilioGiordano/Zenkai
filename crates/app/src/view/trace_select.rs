use gpui_kit::*;
use zenkai_i18n::t;

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document;
use crate::trace_jump::{self, TraceSelection};

impl Workspace {
    fn trace_origin(&self, cx: &App) -> Option<Origin> {
        if self.prompts.blocks_input()
            || self.formula_bar.is_some()
            || self.grid.read(cx).editor().is_some()
        {
            return None;
        }
        let document = self.documents.sheet_on_screen()?;
        Some(Origin::of(document, self.grid.read(cx).selection()))
    }

    // The formula's own references are few, so they are read on the UI thread.
    pub(super) fn select_precedents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.trace_origin(cx) else {
            return;
        };
        let found = self.documents.sheet_on_screen().and_then(|document| {
            document.workbook().map(|workbook| {
                trace_jump::precedents(&workbook, origin.sheet, origin.before.active)
            })
        });
        match found {
            None => self.notify(Severity::Warning, t!("notice.still_calculating"), cx),
            Some(target) => self.apply_trace(target, window, cx),
        }
    }

    // The dependents come from a lookup that can walk the whole sheet, so it runs on the
    // worker and its answer is dropped when the selection moved while it ran.
    pub(super) fn select_dependents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(origin) = self.trace_origin(cx) else {
            return;
        };
        let shared = self
            .documents
            .sheet_on_screen()
            .and_then(|document| document.begin_read());
        let Some(shared) = shared else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.trace_requests += 1;
        let request = self.trace_requests;
        let (sheet, active) = (origin.sheet, origin.before.active);
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    trace_jump::dependents(&document::read_shared(&shared), sheet, active)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                if this.trace_is_current(request, &origin, cx) {
                    this.apply_trace(found, window, cx);
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during a dependents lookup");
            }
        })
        .detach();
    }

    fn trace_is_current(&self, request: u64, origin: &Origin, cx: &App) -> bool {
        request == self.trace_requests
            && self.trace_origin(cx).is_some()
            && self
                .documents
                .sheet_on_screen()
                .is_some_and(|document| origin.is_current(document))
            && self.grid.read(cx).selection() == origin.before
    }

    fn apply_trace(
        &mut self,
        target: Option<TraceSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = target else {
            return;
        };
        if !target.ranges.is_empty() {
            if !self.show_sheet(target.sheet, window, cx)
                || self.active_sheet() != Some(target.sheet)
            {
                return;
            }
            self.grid
                .update(cx, |grid, cx| grid.select_ranges(&target.ranges, cx));
        }
        if target.truncated {
            self.notify(Severity::Info, t!("notice.trace_dependents_cut"), cx);
        }
    }
}
