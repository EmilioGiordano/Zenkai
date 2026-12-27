use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId};

use super::{Severity, Workspace};
use crate::document;
use crate::internal_clip::{CopyOutcome, CopyStamp, InternalClip, copy_still_current};
use crate::job_pill::LongJob;
use crate::visible_cells::CopyShape;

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
        let cancel = self.running_copy.cancel();
        self.start_long_job(LongJob::Calculating, cx);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    InternalClip::copy(&workbook, sheet, range, shape, cut, &cancel)
                })
                .await;
            let update = this.update_in(cx, |this, _, cx| {
                this.end_long_job(LongJob::Calculating, cx);
                if copy_still_current(started, this.copy_stamp()) {
                    this.finish_copy(Some(outcome), sheet, &marquee, cx);
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during a copy");
            }
        })
        .detach();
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
