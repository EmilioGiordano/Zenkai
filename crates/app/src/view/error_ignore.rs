use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::*;

use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

use super::error_convert::{
    Conversion, ConversionOutcome, ConversionPhase, ConversionSlot, ScanKind, runs_in_background,
};
use super::{Severity, Workspace};
use crate::job_pill::LongJob;

enum IgnoreTarget {
    Range(Range),
    Cells(Vec<CellPos>),
}

fn ignore_edit(
    sheet: SheetId,
    target: IgnoreTarget,
    persistent: bool,
    slot: ConversionSlot,
) -> impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static {
    move |wb: &mut Workbook| {
        let cells = match target {
            IgnoreTarget::Range(range) => {
                wb.flagged_number_text(sheet, range, &AtomicBool::new(false))
            }
            IgnoreTarget::Cells(cells) => Ok(cells),
        };
        match cells.and_then(|cells| wb.ignore_number_text(sheet, &cells, persistent)) {
            Ok(count) => {
                slot.fill(ConversionOutcome::Ignored(count));
                Ok(())
            }
            Err(error) => {
                slot.fill(ConversionOutcome::Failed);
                Err(error)
            }
        }
    }
}

impl Workspace {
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
        if runs_in_background(range.cell_count()) {
            self.start_background_scan(ScanKind::Ignore, document, sheet, range, window, cx);
            return;
        }
        let mark = active.edit_mark();
        let slot = ConversionSlot::new();
        let target = IgnoreTarget::Range(range);
        if !self.queue_ignore(document, sheet, target, slot.clone(), window, cx) {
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
            kind: ScanKind::Ignore,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
    }

    pub(super) fn apply_flagged_ignore(
        &mut self,
        cells: Vec<CellPos>,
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
        self.busy = Some(t!("busy.ignoring_errors").into());
        cx.notify();
        if !self.queue_ignore(
            document,
            sheet,
            IgnoreTarget::Cells(cells),
            slot,
            window,
            cx,
        ) {
            self.abandon_scanning(cx);
        }
    }

    fn queue_ignore(
        &mut self,
        document: WorkbookId,
        sheet: SheetId,
        target: IgnoreTarget,
        slot: ConversionSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(active) = self.documents.get(document) else {
            return false;
        };
        let persistent = active.csv.is_none();
        let place = active.place_of(sheet);
        let edit = move |wb: &mut Workbook| {
            let sheet = place.now(wb)?;
            ignore_edit(sheet, target, persistent, slot)(wb)
        };
        if persistent {
            return self.edit_document(document, window, cx, edit);
        }
        let Some(active) = self.documents.get_mut(document) else {
            return false;
        };
        if active.queue_transient(Box::new(edit)).is_err() {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return false;
        }
        self.inserted_lines = None;
        self.flush_edits(document, cx);
        true
    }
}
