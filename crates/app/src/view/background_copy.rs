use gpui_kit::*;
use zenkai_engine::EngineError;
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::{Severity, Workspace};
use crate::document;
use crate::internal_clip::{CopyOutcome, CopyStamp, InternalClip, copy_still_current};
use crate::job_pill::LongJob;
use crate::visible_cells::CopyShape;

// Copied after the copy started, here or in another program. A clipboard that cannot be read
// says nothing, and an empty one reads the same.
fn holds_another_text(before: Option<ClipboardItem>, now: Option<ClipboardItem>) -> bool {
    let (Some(before), Some(now)) = (before, now) else {
        return false;
    };
    now.text().is_some_and(|text| before.text() != Some(text))
}

impl Workspace {
    pub(super) fn copy_in_background(
        &mut self,
        range: Range,
        marquee: Vec<Range>,
        shape: CopyShape,
        cut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let sheet = document.sheet;
        let Some(started) = self.copy_stamp() else {
            return;
        };
        self.running_copy.start(started.document, cut);
        let cancel = self.running_copy.cancel();
        let clipboard_before = cx.read_from_clipboard();
        self.start_long_job(LongJob::Calculating, cx);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    InternalClip::copy(&workbook, sheet, range, shape, cut, &cancel)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.end_long_job(LongJob::Calculating, cx);
                if this.running_copy.request() != started.request {
                    return;
                }
                this.running_copy.end();
                let copied = matches!(outcome, Ok(CopyOutcome::Copied(_)));
                if copied && holds_another_text(clipboard_before, cx.read_from_clipboard()) {
                    let reason = if cut {
                        t!("notice.cut_replaced")
                    } else {
                        t!("notice.copy_replaced")
                    };
                    this.notify_copy_failed(&reason, cx);
                    return;
                }
                if copy_still_current(started, this.copy_stamp()) {
                    this.finish_copy(Some(outcome), sheet, &marquee, cx);
                } else {
                    this.finish_copy_left_behind(outcome, sheet, cx);
                }
                this.run_waiting_paste(copied, window, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during a copy");
            }
        })
        .detach();
    }

    // An edit is about to change the cells it reads. The clipboard keeps what it had, so the
    // user is told that nothing was copied.
    pub(super) fn cancel_copy_of(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self.running_copy.reads(id) {
            let reason = if self.running_copy.is_cut() {
                t!("notice.cut_cancelled")
            } else {
                t!("notice.copy_cancelled")
            };
            self.running_copy.supersede();
            self.notify_copy_failed(&reason, cx);
        }
    }

    // One notice for the copy and for the paste that waited for it.
    fn notify_copy_failed(&mut self, reason: &str, cx: &mut Context<Self>) {
        let text = if self.waiting_paste.take().is_some() {
            format!("{reason} {}", t!("notice.nothing_pasted"))
        } else {
            reason.to_string()
        };
        self.notify(Severity::Warning, text, cx);
    }

    // Its workbook is closed or off screen, so only its text is left, as after a copy that
    // ended before the user went to another workbook.
    fn finish_copy_left_behind(
        &mut self,
        outcome: Result<CopyOutcome, EngineError>,
        sheet: SheetId,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(CopyOutcome::Copied(clip)) => {
                self.left_copy = Some(clip.left_copy());
                self.clipboard_source = None;
                cx.write_to_clipboard(ClipboardItem::new_string(clip.text));
            }
            refused => self.finish_copy(Some(refused), sheet, &[], cx),
        }
    }

    fn copy_stamp(&self) -> Option<CopyStamp> {
        let document = self.documents.active()?;
        Some(CopyStamp {
            request: self.running_copy.request(),
            document: document.id,
            generation: document.generation(),
        })
    }
}
