use std::path::Path;

use gpui_kit::*;
use zenkai_engine::EngineError;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};
use crate::close_prompt::{Departure, Next, Purpose, Settled};
use crate::document::Document;
use crate::entry::{Entry, LinkStatus};
use crate::failure::save_failure;

impl Workspace {
    pub(super) fn begin_departure(
        &mut self,
        departure: Departure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.departure = Some(departure);
        self.continue_departure(window, cx);
    }

    fn continue_departure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.departure.as_mut() {
            Some(departure) => departure.next(),
            None => return,
        };
        match next {
            Next::Save(id) => self.save_for_departure(id, window, cx),
            Next::Done => self.finish_departure(window, cx),
        }
    }

    // The workbook comes on screen first so the user sees which one is being saved, and a
    // Save As dialog for a workbook never saved has a visible subject.
    fn save_for_departure(&mut self, id: WorkbookId, window: &mut Window, cx: &mut Context<Self>) {
        let is_link = matches!(self.documents.entry(id), Some(Entry::Link(_)));
        if self.documents.entry(id).is_none() {
            self.save_ended(id, false, window, cx);
            return;
        }
        self.switch_to(id, window, cx);
        if !is_link {
            self.save_before_closing(id, window, cx);
            return;
        }
        let loading = matches!(
            self.documents.entry(id),
            Some(Entry::Link(link)) if link.status == LinkStatus::Loading
        );
        if !loading {
            self.save_ended(id, false, window, cx);
        }
    }

    pub(super) fn departure_load_finished(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.departure.as_ref().and_then(Departure::current) != Some(id) {
            return;
        }
        if self.documents.is_loaded(id) {
            self.save_before_closing(id, window, cx);
        } else {
            self.save_ended(id, false, window, cx);
        }
    }

    // An earlier save left the other sheets of a CSV in the workbook; now they would be lost, so
    // what the user accepted then is asked again.
    fn save_before_closing(&mut self, id: WorkbookId, window: &mut Window, cx: &mut Context<Self>) {
        let binding = self
            .documents
            .get_mut(id)
            .and_then(|document| document.csv.as_mut());
        if let Some(binding) = binding {
            binding.accepted.sheets = false;
        }
        self.save_document(id, window, cx);
    }

    // Every exit of the save chain reports here, whether the workbook ended up saved or not.
    pub(super) fn save_ended(
        &mut self,
        id: WorkbookId,
        saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.large_csv_confirmed.remove(&id);
        let settled = match self.departure.as_mut() {
            Some(departure) => departure.settled(id, saved),
            None => return,
        };
        match settled {
            Settled::Ignored => {}
            Settled::Continue => self.continue_departure(window, cx),
            Settled::Aborted => self.abort_departure(cx),
        }
    }

    // A CSV never holds the whole workbook, so a CSV export that ends a save leaves the
    // workbook unsaved and the close stops; the notice says why, or the real error.
    pub(super) fn csv_export_ended(
        &mut self,
        id: WorkbookId,
        path: &Path,
        sheets: usize,
        written: Result<(), EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closing = self
            .departure
            .as_ref()
            .and_then(|departure| departure.purpose_waiting_on(id));
        self.save_ended(id, false, window, cx);
        match (written, closing) {
            (Err(EngineError::Cancelled), _) => {
                self.notify(Severity::Info, t!("notice.export_cancelled"), cx)
            }
            (Err(error), _) => self.notify_failure(save_failure(path, &error), cx),
            (Ok(()), Some(Purpose::Tab(_))) => self.notify(
                Severity::Warning,
                t!("close.csv_kept_tab", path = path.display()),
                cx,
            ),
            (Ok(()), Some(Purpose::App)) => self.notify(
                Severity::Warning,
                t!("close.csv_kept_app", path = path.display()),
                cx,
            ),
            (Ok(()), None) if sheets > 1 => self.notify(
                Severity::Warning,
                t!("notice.saved_active_sheet_only", path = path.display()),
                cx,
            ),
            (Ok(()), None) => self.notify(
                Severity::Info,
                t!("notice.saved_to", path = path.display()),
                cx,
            ),
        }
    }

    fn finish_departure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(departure) = self.departure.take() else {
            return;
        };
        match departure.purpose {
            Purpose::Tab(id) => self.finish_close(id, window, cx),
            Purpose::App => {
                let edits_of = |id| self.documents.get(id).map(Document::edit_count);
                let plan = departure.into_plan(edits_of);
                self.run_close(plan, window, cx)
            }
        }
    }

    fn abort_departure(&mut self, cx: &mut Context<Self>) {
        let Some(departure) = self.departure.take() else {
            return;
        };
        if departure.purpose == Purpose::App {
            self.close_called_off(cx);
            self.notify(Severity::Warning, t!("close.not_closed"), cx);
        }
    }
}
