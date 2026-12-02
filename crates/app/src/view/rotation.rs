use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::{MAX_COLS, MAX_ROWS, Range, Rotation, SheetId, StyleChange, WorkbookId};

use super::{Severity, Workspace};
use crate::document::EditMark;
use crate::filter::apply::{Ended, JobOutcome};
use crate::job_pill::LongJob;

// Above this many cells a rotation runs in the background with the busy pill;
// rows 1:12 (196,608 cells) and one whole row still run at once.
const BACKGROUND_CELLS: u64 = 200_000;

// A rotation queued and not ended. Cancelling stops the style before it starts, or
// takes the write back when it arrives while writing, with no undo step left.
pub(super) struct RotationJob {
    document: WorkbookId,
    cancel: Arc<AtomicBool>,
    outcome: Arc<JobOutcome>,
    label: SharedString,
    mark: EditMark,
}

fn rotation_label(range: Range) -> SharedString {
    let all_rows = range.rows() == MAX_ROWS;
    let all_cols = range.cols() == MAX_COLS;
    if all_rows && all_cols {
        t!("busy.rotating_sheet").into()
    } else if all_rows {
        let (first, last) = (range.start.col, range.end.col);
        if first == last {
            t!("busy.rotating_column", column = first.letters()).into()
        } else {
            t!(
                "busy.rotating_columns",
                first = first.letters(),
                last = last.letters()
            )
            .into()
        }
    } else if all_cols {
        t!(
            "busy.rotating_rows",
            first = range.start.row,
            last = range.end.row
        )
        .into()
    } else {
        t!("busy.rotating").into()
    }
}

impl Workspace {
    // Every preset applies to the selection in one undo step; F4 repeats it through
    // the last style. A still-calculating workbook reads no active cell.
    pub(super) fn rotate_preset(
        &mut self,
        rotation: Rotation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_sheet().is_none() {
            return;
        }
        // While a recalculation holds the workbook the style is unknown.
        if self
            .documents
            .active()
            .and_then(|document| document.workbook())
            .is_none()
        {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        self.rotate(StyleChange::Rotation(rotation), window, cx);
    }

    fn rotate(&mut self, change: StyleChange, window: &mut Window, cx: &mut Context<Self>) {
        self.last_style = Some(change.clone());
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let range = self.selection(cx);
        if range.cell_count() > BACKGROUND_CELLS {
            self.rotate_in_background(sheet, range, change, window, cx);
        } else {
            self.style(change, window, cx);
        }
    }

    fn rotate_in_background(
        &mut self,
        sheet: SheetId,
        range: Range,
        change: StyleChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompts.blocks_input() {
            return;
        }
        let Some(id) = self.documents.active_id() else {
            return;
        };
        if self.clipboard_source.take().is_some() {
            self.grid.update(cx, |grid, cx| grid.set_marquee(None, cx));
        }
        let Some(mark) = self.documents.get(id).map(|document| document.edit_mark()) else {
            return;
        };
        let label = rotation_label(range);
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(JobOutcome::default());
        let (job_cancel, job_outcome) = (cancel.clone(), outcome.clone());
        let queued = self.edit_document(id, window, cx, move |wb| {
            if job_cancel.load(Ordering::SeqCst) {
                job_outcome.set(Ended::Skipped);
                return Ok(());
            }
            let ended = match wb.apply_style(sheet, range, change) {
                Err(error) => {
                    job_outcome.set(Ended::Failed);
                    return Err(error);
                }
                Ok(()) if job_cancel.load(Ordering::SeqCst) => match wb.undo() {
                    Ok(()) => Ended::Undone,
                    Err(error) => {
                        tracing::warn!(%error, "a canceled rotation could not be taken back");
                        Ended::Applied
                    }
                },
                Ok(()) => Ended::Applied,
            };
            job_outcome.set(ended);
            Ok(())
        });
        if queued {
            self.busy = Some(label.clone());
            self.rotation_job = Some(RotationJob {
                document: id,
                cancel,
                outcome,
                label,
                mark,
            });
            self.start_long_job(LongJob::Rotating, cx);
        }
    }

    pub(super) fn cancel_rotation(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.rotation_job {
            job.cancel.store(true, Ordering::SeqCst);
            cx.notify();
        }
    }

    pub(super) fn rotation_is_running(&self) -> bool {
        self.rotation_job.as_ref().is_some_and(|job| {
            Some(job.document) == self.documents.active_id()
        })
    }

    // Called when a batch of edits ends: the job's answer is read here, on the UI thread.
    pub(super) fn finish_rotation_job(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(job) = self
            .rotation_job
            .as_ref()
            .filter(|job| job.document == id)
        else {
            return;
        };
        if job.outcome.get() == Ended::Pending && self.documents.get(id).is_some() {
            return;
        }
        let Some(job) = self.rotation_job.take() else {
            return;
        };
        self.end_long_job(LongJob::Rotating, cx);
        self.clear_busy(job.label.as_ref(), cx);
        match job.outcome.get() {
            Ended::Applied | Ended::Pending => {}
            Ended::Failed => {}
            Ended::Skipped | Ended::Undone => {
                if let Some(document) = self.documents.get_mut(id)
                    && document.forget_unchanged_edit(job.mark)
                {
                    self.retitle = true;
                }
                self.notify(Severity::Info, t!("notice.rotation_cancelled"), cx);
            }
        }
    }

    // The document the rotation ran in is gone, or a newer one took its place.
    pub(super) fn abandon_rotation_job(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .rotation_job
            .as_ref()
            .is_some_and(|job| job.document == id)
        {
            self.rotation_job = None;
            self.end_long_job(LongJob::Rotating, cx);
        }
    }
}
