use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Loss, Operation, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document::{self, Document, EditMark};
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Choice, Written};
use crate::job_pill::LongJob;
use crate::paste_special::State;

pub(super) type CancelPaste = Arc<AtomicBool>;

// What an OK on the dialog set going. The state and the copy are kept so that a Cancel in the
// warning brings the dialog back as it was.
pub(super) struct Pasting {
    pub(super) origin: Origin,
    pub(super) state: State,
    pub(super) clip: Arc<InternalClip>,
    // The area the paste covers, and the runs of it that are written: the visible ones
    // when a filter hides rows of a selection one copied cell fills.
    pub(super) target: Range,
    pub(super) runs: Vec<Range>,
    pub(super) cancel: CancelPaste,
}

pub(super) struct Alert {
    pub(super) losses: Vec<Loss>,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) continue_focus: FocusHandle,
    // The warning opens from a place without a window, so the next frame focuses it.
    pub(super) focus_pending: bool,
}

#[derive(Clone, Debug)]
enum Finished {
    Written { text_left: u64 },
    Changed(Vec<Loss>),
    Cancelled,
    Failed,
}

type Outcome = Arc<Mutex<Option<Finished>>>;

pub(super) enum Stage {
    Checking,
    Alert(Alert),
    Writing { outcome: Outcome, mark: EditMark },
}

pub(super) struct PasteRun {
    pub(super) pasting: Pasting,
    pub(super) stage: Stage,
}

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
    pub(super) fn paste_special_running(&self) -> bool {
        matches!(
            self.paste_run,
            Some(PasteRun {
                stage: Stage::Checking | Stage::Writing { .. },
                ..
            })
        )
    }

    // While a paste writes the grid takes no edits and drops keystrokes, so none is replayed.
    pub(super) fn paste_special_blocks_editing(&self) -> bool {
        self.paste_run.as_ref().is_some_and(|run| {
            matches!(run.stage, Stage::Writing { .. })
                && Some(run.pasting.origin.document) == self.documents.active_id()
        })
    }

    pub(super) fn paste_special_busy_label(&self) -> &'static str {
        let Some(run) = &self.paste_run else {
            return t!("busy.paste_special");
        };
        if matches!(run.stage, Stage::Checking) {
            return t!("busy.paste_special_checking");
        }
        match run.pasting.state.choice().operation {
            Operation::None => t!("busy.paste_special"),
            Operation::Add => t!("busy.paste_special_add"),
            Operation::Subtract => t!("busy.paste_special_subtract"),
            Operation::Multiply => t!("busy.paste_special_multiply"),
            Operation::Divide => t!("busy.paste_special_divide"),
        }
    }

    pub(super) fn begin_paste_special(
        &mut self,
        pasting: Pasting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let choice = pasting.state.choice();
        if choice.operation == Operation::None {
            self.paste_run = Some(PasteRun {
                pasting,
                stage: Stage::Checking,
            });
            self.write_paste_special(Vec::new(), window, cx);
            return;
        }
        let Some(shared) = self.documents.active().and_then(Document::begin_read) else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let clip = pasting.clip.clone();
        let sheet = pasting.origin.sheet;
        let runs = pasting.runs.clone();
        let cancel = pasting.cancel.clone();
        let started = cancel.clone();
        self.paste_run = Some(PasteRun {
            pasting,
            stage: Stage::Checking,
        });
        self.start_long_job(LongJob::PastingSpecial, cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    clip.losses(
                        &document::read_shared(&shared),
                        sheet,
                        &runs,
                        choice,
                        &cancel,
                    )
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_paste_check(&started, found, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while a paste was checked");
            }
        })
        .detach();
        cx.notify();
    }

    fn finish_paste_check(
        &mut self,
        started: &CancelPaste,
        found: Result<Vec<Loss>, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ours = self.paste_run.as_ref().is_some_and(|run| {
            matches!(run.stage, Stage::Checking) && Arc::ptr_eq(&run.pasting.cancel, started)
        });
        if !ours {
            return;
        }
        self.end_long_job(LongJob::PastingSpecial, cx);
        let current = match (&self.paste_run, self.documents.active()) {
            (Some(run), Some(document)) => run.pasting.origin.is_current(document),
            _ => false,
        };
        match found {
            Ok(losses) if current && losses.is_empty() => {
                self.write_paste_special(Vec::new(), window, cx)
            }
            Ok(losses) if current => self.open_paste_alert(losses, cx),
            Ok(_) | Err(EngineError::Cancelled) => self.stop_paste_special(window, cx),
            Err(error) => {
                self.paste_run = None;
                self.notify_edit_error(&error, cx);
            }
        }
    }

    fn open_paste_alert(&mut self, losses: Vec<Loss>, cx: &mut Context<Self>) {
        let Some(run) = self.paste_run.as_mut() else {
            return;
        };
        run.stage = Stage::Alert(Alert {
            losses,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            continue_focus: cx.focus_handle().tab_stop(true),
            focus_pending: true,
        });
        cx.notify();
    }

    // Nothing was written: the run ends and the status bar says so.
    fn stop_paste_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_run = None;
        self.notify(Severity::Info, t!("notice.paste_special_cancelled"), cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn cancel_paste_special(&mut self, cx: &mut Context<Self>) {
        if self.paste_special_running()
            && let Some(run) = &self.paste_run
        {
            run.pasting.cancel.store(true, Ordering::SeqCst);
            cx.notify();
        }
    }

    pub(super) fn close_paste_warning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(
            self.paste_run,
            Some(PasteRun {
                stage: Stage::Alert(_),
                ..
            })
        ) {
            return;
        }
        if let Some(PasteRun { pasting, .. }) = self.paste_run.take() {
            self.reopen_paste_special(pasting.state, pasting.clip, window, cx);
        }
    }

    pub(super) fn confirm_paste_warning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PasteRun {
            stage: Stage::Alert(alert),
            ..
        }) = &self.paste_run
        else {
            return;
        };
        let approved = alert.losses.clone();
        self.focus_grid(window, cx);
        self.write_paste_special(approved, window, cx);
    }

    pub(super) fn cycle_paste_warning_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(PasteRun {
            stage: Stage::Alert(alert),
            ..
        }) = &self.paste_run
        {
            crate::dialog_focus::cycle(&alert.focus, 2, forward, window, cx);
        }
    }

    // Called each frame: a warning that opened without a window takes its focus here.
    pub(super) fn focus_pending_paste_alert(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(PasteRun {
            stage: Stage::Alert(alert),
            ..
        }) = &mut self.paste_run
            && std::mem::take(&mut alert.focus_pending)
        {
            window.focus(&alert.cancel_focus, cx);
        }
    }

    fn write_paste_special(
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

    // The active workbook changed: a check in progress stops and a warning goes away. A write
    // already queued belongs to its own workbook and finishes there.
    pub(super) fn reset_paste_special_run(&mut self, cx: &mut Context<Self>) {
        match self.paste_run.as_ref().map(|run| &run.stage) {
            Some(Stage::Checking) => {
                if let Some(run) = self.paste_run.take() {
                    run.pasting.cancel.store(true, Ordering::SeqCst);
                }
                self.end_long_job(LongJob::PastingSpecial, cx);
            }
            Some(Stage::Alert(_)) => self.paste_run = None,
            Some(Stage::Writing { .. }) | None => {}
        }
        cx.notify();
    }

    // The document the paste ran in is gone, or a newer one took its place.
    pub(super) fn abandon_paste_special(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .paste_run
            .as_ref()
            .is_some_and(|run| run.pasting.origin.document == id)
        {
            let running = self.paste_special_running();
            self.paste_run = None;
            if running {
                self.end_long_job(LongJob::PastingSpecial, cx);
            }
        }
    }
}
