use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::*;

use zenkai_engine::{Engine, EngineError, NumberTextOutcome, NumberTextScan};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::error_convert::{
    Conversion, ConversionOutcome, ConversionPhase, ConversionSlot, ScanFound, ScanKind,
    runs_in_background,
};
use super::error_convert_report::{Settled, conversion_report, ignore_report, settle};
use super::{Severity, Workspace};
use crate::document::{self, Document};
use crate::job_pill::{LongJob, SHOW_AFTER};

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
        if runs_in_background(range.cell_count()) {
            self.start_background_scan(ScanKind::Convert, document, sheet, range, window, cx);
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
        let (mark, place) = (active.edit_mark(), active.place_of(sheet));
        let slot = ConversionSlot::new();
        let filler = slot.clone();
        let queued = self.edit_document(document, window, cx, move |wb| {
            let outcome = place
                .now(wb)
                .and_then(|sheet| wb.convert_number_text(sheet, range));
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
            kind: ScanKind::Convert,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
    }

    pub(super) fn start_background_scan(
        &mut self,
        kind: ScanKind,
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
            kind,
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
                    match kind {
                        ScanKind::Convert => workbook
                            .scan_number_text(sheet, range, &cancel)
                            .map(ScanFound::Numbers),
                        ScanKind::Ignore => workbook
                            .flagged_number_text(sheet, range, &cancel)
                            .map(ScanFound::Flagged),
                    }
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
        scanned: Result<ScanFound, EngineError>,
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
        let kind = self.conversion.as_ref().map(|conversion| conversion.kind);
        let cancelled = self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.cancel.load(Ordering::Relaxed));
        if cancelled && let Some(kind) = kind {
            self.abandon_scanning(cx);
            self.notify(Severity::Info, kind.cancelled_text(), cx);
            return;
        }
        let found = match scanned {
            Ok(found) => found,
            Err(EngineError::Cancelled) => {
                self.abandon_scanning(cx);
                self.notify(
                    Severity::Info,
                    kind.map_or(t!("error_checking.cancelled"), ScanKind::cancelled_text),
                    cx,
                );
                return;
            }
            Err(error) => {
                self.abandon_scanning(cx);
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
        };
        if found.finds_nothing() {
            self.abandon_scanning(cx);
            match found {
                ScanFound::Numbers(_) => {
                    let (severity, text) = conversion_report(&NumberTextOutcome::default());
                    self.notify(severity, text, cx);
                }
                ScanFound::Flagged(_) => {
                    self.notify(Severity::Info, t!("error_checking.none_found"), cx);
                }
            }
            return;
        }
        match found {
            ScanFound::Numbers(scan) => self.apply_scanned_numbers(scan, window, cx),
            ScanFound::Flagged(cells) => self.apply_flagged_ignore(cells, window, cx),
        }
    }

    fn apply_scanned_numbers(
        &mut self,
        scan: NumberTextScan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn abandon_scanning(&mut self, cx: &mut Context<Self>) {
        self.conversion = None;
        self.end_conversion_job(cx);
    }

    pub(super) fn end_conversion_job(&mut self, cx: &mut Context<Self>) {
        self.clear_busy(t!("busy.searching"), cx);
        self.clear_busy(t!("busy.converting_numbers"), cx);
        self.clear_busy(t!("busy.ignoring_errors"), cx);
        self.end_long_job(LongJob::ConvertingNumbers, cx);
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
        self.end_conversion_job(cx);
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
            self.end_conversion_job(cx);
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
