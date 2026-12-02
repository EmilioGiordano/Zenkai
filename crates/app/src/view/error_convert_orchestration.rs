use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::*;

use zenkai_engine::{Engine, EngineError, NumberTextOutcome, NumberTextScan, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::error_convert::{Conversion, ConversionOutcome, ConversionPhase, ConversionSlot};
use super::error_convert_report::{Settled, conversion_report, ignore_report, settle};
use super::{Severity, Workspace};
use crate::document::{self, Document};
use crate::job_pill::{LongJob, SHOW_AFTER};

const BACKGROUND_CELLS: u64 = 10_000;

impl Workspace {
    pub(super) fn start_conversion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.user_is_editing(cx) {
            return;
        }
        let Some((document, sheet, range)) = self.conversion_origin(cx) else {
            return;
        };
        let read_only = self
            .documents
            .active()
            .is_some_and(|document| document.read_only);
        if read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if self.conversion.is_some() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        if range.cell_count() > BACKGROUND_CELLS {
            self.start_background_conversion(document, sheet, range, window, cx);
        } else {
            self.queue_conversion(document, sheet, range, window, cx);
        }
    }

    fn queue_conversion(
        &mut self,
        document: WorkbookId,
        sheet: SheetId,
        range: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.documents.get(document) else {
            return;
        };
        let mark = active.edit_mark();
        let slot = ConversionSlot::new();
        let filler = slot.clone();
        let queued = self.edit_document(document, window, cx, move |wb| {
            let outcome = wb.convert_number_text(sheet, range);
            match outcome {
                Ok(outcome) => {
                    filler.fill(ConversionOutcome::Converted(outcome));
                    Ok(())
                }
                Err(error) => {
                    filler.fill(ConversionOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            return;
        }
        self.conversion = Some(Conversion {
            document,
            sheet,
            slot,
            mark,
            cancel: Arc::new(AtomicBool::new(false)),
            request: self.conversion_requests,
            phase: ConversionPhase::Applying,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
    }

    fn start_background_conversion(
        &mut self,
        document: WorkbookId,
        sheet: SheetId,
        range: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.documents.get(document) else {
            return;
        };
        if active.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let Some(shared) = active.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.conversion_requests += 1;
        let request = self.conversion_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        self.conversion = Some(Conversion {
            document,
            sheet,
            slot: ConversionSlot::new(),
            mark: active.edit_mark(),
            cancel: Arc::clone(&cancel),
            request,
            phase: ConversionPhase::Scanning,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
        let label = t!("busy.searching").to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let update = this.update(cx, |this: &mut Workspace, cx| {
                if this
                    .conversion
                    .as_ref()
                    .is_some_and(|conversion| conversion.request == request)
                {
                    this.busy = Some(label.into());
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the searching pill");
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    workbook.scan_number_text(sheet, range, &cancel)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_scanning(request, scanned, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while numbers were scanned");
            }
        })
        .detach();
    }

    fn finish_scanning(
        &mut self,
        request: u64,
        scanned: Result<NumberTextScan, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(t!("busy.searching"), cx);
        let fresh = self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.request == request);
        if !fresh {
            return;
        }
        let cancelled = self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.cancel.load(Ordering::Relaxed));
        if cancelled {
            self.abandon_scanning(cx);
            self.notify(Severity::Info, t!("error_checking.cancelled"), cx);
            return;
        }
        let scan = match scanned {
            Ok(scan) => scan,
            Err(EngineError::Cancelled) => {
                self.abandon_scanning(cx);
                self.notify(Severity::Info, t!("error_checking.cancelled"), cx);
                return;
            }
            Err(error) => {
                self.abandon_scanning(cx);
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
        };
        if scan.cells.is_empty()
            && scan.kept_zeros == 0
            && scan.kept_long == 0
            && scan.ambiguous == 0
            && scan.merged == 0
        {
            self.abandon_scanning(cx);
            let (severity, text) = conversion_report(&NumberTextOutcome::default());
            self.notify(severity, text, cx);
            return;
        }
        let Some(conversion) = self.conversion.as_mut() else {
            return;
        };
        conversion.phase = ConversionPhase::Applying;
        let (document, sheet, slot) = (
            conversion.document,
            conversion.sheet,
            conversion.slot.clone(),
        );
        self.busy = Some(t!("busy.converting_numbers").into());
        cx.notify();
        let queued = self.edit_document(document, window, cx, move |wb| {
            match wb.apply_number_text(sheet, &scan) {
                Ok(outcome) => {
                    slot.fill(ConversionOutcome::Converted(outcome));
                    Ok(())
                }
                Err(error) => {
                    slot.fill(ConversionOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            self.abandon_scanning(cx);
        }
    }

    fn abandon_scanning(&mut self, cx: &mut Context<Self>) {
        self.conversion = None;
        self.clear_busy(t!("busy.searching"), cx);
        self.clear_busy(t!("busy.converting_numbers"), cx);
        self.end_long_job(LongJob::ConvertingNumbers, cx);
    }

    pub(super) fn start_ignore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.user_is_editing(cx) {
            return;
        }
        if self.prompts.blocks_input() || self.editing_blocked() {
            return;
        }
        let Some((document, sheet, range)) = self.conversion_origin(cx) else {
            return;
        };
        let Some(active) = self.documents.get(document) else {
            return;
        };
        if active.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if self.conversion.is_some() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let persistent = active.csv.is_none();
        let mark = active.edit_mark();
        let slot = ConversionSlot::new();
        let filler = slot.clone();
        let queued = if persistent {
            self.edit_document(document, window, cx, move |wb| {
                let outcome = wb
                    .flagged_number_text(sheet, range)
                    .and_then(|cells| wb.ignore_number_text(sheet, &cells, true))
                    .map(ConversionOutcome::Ignored);
                match outcome {
                    Ok(outcome) => {
                        filler.fill(outcome);
                        Ok(())
                    }
                    Err(error) => {
                        filler.fill(ConversionOutcome::Failed);
                        Err(error)
                    }
                }
            })
        } else {
            let Some(active) = self.documents.get_mut(document) else {
                return;
            };
            if active
                .queue_transient(Box::new(move |wb: &mut Workbook| {
                    let outcome = wb
                        .flagged_number_text(sheet, range)
                        .and_then(|cells| wb.ignore_number_text(sheet, &cells, false))
                        .map(ConversionOutcome::Ignored);
                    match outcome {
                        Ok(outcome) => {
                            filler.fill(outcome);
                            Ok(())
                        }
                        Err(error) => {
                            filler.fill(ConversionOutcome::Failed);
                            Err(error)
                        }
                    }
                }))
                .is_err()
            {
                self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
                return;
            }
            self.flush_edits(document, cx);
            true
        };
        if !queued {
            return;
        }
        self.conversion = Some(Conversion {
            document,
            sheet,
            slot,
            mark,
            cancel: Arc::new(AtomicBool::new(false)),
            request: self.conversion_requests,
            phase: ConversionPhase::Applying,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
    }

    // Called when a batch of `id` ends: the conversion reports once its own batch has.
    // While the background scan runs, unrelated batches change nothing.
    pub(super) fn finish_conversion(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(conversion) = self.conversion.as_ref().filter(|c| c.document == id) else {
            return;
        };
        if conversion.phase == ConversionPhase::Scanning {
            return;
        }
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let settled = settle(conversion.slot.read(), queued);
        if settled == Settled::Pending {
            return;
        }
        let Some(conversion) = self.conversion.take() else {
            return;
        };
        self.clear_busy(t!("busy.converting_numbers"), cx);
        self.end_long_job(LongJob::ConvertingNumbers, cx);
        if settled.wrote_nothing()
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(conversion.mark)
        {
            self.retitle = true;
        }
        self.refresh_error_state(cx);
        match settled {
            Settled::Converted(outcome) => {
                let (severity, text) = conversion_report(&outcome);
                self.notify(severity, text, cx);
            }
            Settled::Ignored(0) => {
                self.notify(Severity::Info, t!("error_checking.none_found"), cx);
            }
            Settled::Ignored(count) => {
                self.notify(Severity::Info, ignore_report(count), cx);
            }
            Settled::Pending | Settled::Silent => {}
        }
    }

    // The document the conversion ran in is gone, or a newer one took its place.
    pub(super) fn abandon_conversion(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.document == id)
        {
            self.conversion = None;
            self.clear_busy(t!("busy.searching"), cx);
            self.clear_busy(t!("busy.converting_numbers"), cx);
            self.end_long_job(LongJob::ConvertingNumbers, cx);
        }
    }

    pub(super) fn finish_undo_transient(&mut self, id: WorkbookId, _cx: &mut Context<Self>) {
        let Some((document, mark, slot)) = self.undo_transient.take() else {
            return;
        };
        if document != id {
            return;
        }
        if slot.take()
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(mark)
        {
            self.retitle = true;
        }
    }
}
