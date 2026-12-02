use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{EngineError, Loss, Operation};
use zenkai_i18n::t;

use super::paste_special_run::{CancelPaste, PasteRun, Pasting, Stage};
use super::{Severity, Workspace};
use crate::document::{self, Document};
use crate::job_pill::LongJob;

impl Workspace {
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

    pub(super) fn finish_paste_check(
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

    // Nothing was written: the run ends and the status bar says so.
    pub(super) fn stop_paste_special(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_run = None;
        self.notify(Severity::Info, t!("notice.paste_special_cancelled"), cx);
        self.focus_grid(window, cx);
    }
}
