use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Loss, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::paste_special_run::{CancelPaste, Finished, Outcome, PasteRun, Stage};
use super::{Severity, Workspace};
use crate::document::Document;
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Choice, Written};
use crate::job_pill::LongJob;

// What the worker needs of a paste, which outlives the UI's own record of it.
struct Job {
    clip: Arc<InternalClip>,
    cancel: CancelPaste,
    sheet: SheetId,
    runs: Vec<Range>,
    choice: Choice,
}

fn write_of(
    workbook: &mut Workbook,
    job: &Job,
    approved: &[Loss],
) -> Result<Finished, EngineError> {
    let cancel = &job.cancel;
    if cancel.load(Ordering::SeqCst) {
        return Ok(Finished::Cancelled);
    }
    match job
        .clip
        .write(workbook, job.sheet, &job.runs, job.choice, approved, cancel)
    {
        Ok(Written::Done { text_left, wrote }) => {
            // A cancel that came while it wrote takes the paste back, as a cancelled filter does.
            if wrote && cancel.load(Ordering::SeqCst) {
                workbook.undo()?;
                return Ok(Finished::Cancelled);
            }
            Ok(Finished::Written { text_left })
        }
        Ok(Written::Changed(found)) => Ok(Finished::Changed(found)),
        Err(EngineError::Cancelled) => Ok(Finished::Cancelled),
        Err(error) => Err(error),
    }
}

impl Workspace {
    pub(super) fn write_paste_special(
        &mut self,
        approved: Vec<Loss>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(PasteRun { pasting, .. }) = self.paste_run.take() else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let current = pasting.origin.is_current(document);
        let mark = document.edit_mark();
        let still_copied = self
            .current_clip(cx)
            .is_some_and(|clip| Arc::ptr_eq(&clip, &pasting.clip));
        if !current || !still_copied {
            self.notify(Severity::Info, t!("notice.paste_special_cancelled"), cx);
            return;
        }
        let (sheet, target) = (pasting.origin.sheet, pasting.target);
        let clip = pasting.clip.clone();
        // A cut ends with its first paste, as in Excel; a copy stays ready.
        let keep = (!clip.cut).then(|| clip.clone());
        let cut_source = clip.cut.then_some(clip.range);
        let outcome: Outcome = Arc::default();
        let job_outcome = outcome.clone();
        let job = Job {
            clip,
            cancel: pasting.cancel.clone(),
            sheet,
            runs: pasting.runs.clone(),
            choice: pasting.state.choice(),
        };
        let queued = self.edit(window, cx, move |workbook| {
            let (settled, result) = match write_of(workbook, &job, &approved) {
                Ok(finished) => (finished, Ok(())),
                Err(error) => (Finished::Failed, Err(error)),
            };
            *job_outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(settled);
            result
        });
        self.clipboard_source = keep;
        if !queued {
            return;
        }
        self.forget_review_range(sheet, target, cx);
        if let Some(source) = cut_source {
            self.forget_review_range(sheet, source, cx);
        }
        self.grid.update(cx, |grid, cx| {
            grid.set_marquee(None, cx);
            grid.select(target.start, target.end, cx);
        });
        self.paste_run = Some(PasteRun {
            pasting,
            stage: Stage::Writing { outcome, mark },
        });
        self.start_long_job(LongJob::PastingSpecial, cx);
    }

    // Called when a batch of `id` ends: the paste reports once its own batch has.
    pub(super) fn finish_paste_special(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(PasteRun {
            pasting,
            stage: Stage::Writing { outcome, .. },
        }) = &self.paste_run
        else {
            return;
        };
        if pasting.origin.document != id {
            return;
        }
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let finished = outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(finished) = finished else {
            if !queued {
                self.abandon_paste_special(id, cx);
            }
            return;
        };
        let Some(PasteRun {
            pasting,
            stage: Stage::Writing { mark, .. },
        }) = self.paste_run.take()
        else {
            return;
        };
        self.end_long_job(LongJob::PastingSpecial, cx);
        let wrote_nothing = matches!(finished, Finished::Changed(_) | Finished::Cancelled);
        if wrote_nothing
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(mark)
        {
            self.retitle = true;
        }
        match finished {
            Finished::Written { text_left } if text_left > 0 => self.notify(
                Severity::Info,
                t!("notice.paste_special_text_left", count = text_left),
                cx,
            ),
            Finished::Written { .. } | Finished::Failed => {}
            Finished::Cancelled => {
                self.notify(Severity::Info, t!("notice.paste_special_cancelled"), cx)
            }
            Finished::Changed(found) => {
                self.paste_run = Some(PasteRun {
                    pasting,
                    stage: Stage::Checking,
                });
                self.open_paste_alert(found, cx);
            }
        }
    }
}
