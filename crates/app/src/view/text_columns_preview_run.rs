use gpui_kit::*;
use zenkai_engine::EngineError;

use super::Workspace;
use super::text_columns::{PREVIEW_ROWS, Session};
use super::text_columns_model::{Preview, cap_preview};
use crate::document;

impl Workspace {
    // The preview reads the first rows on a background thread; only the newest request lands.
    pub(super) fn refresh_text_preview(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !wizard.origin.is_current(document) {
            return;
        }
        self.text_preview_requests += 1;
        let request = self.text_preview_requests;
        wizard.preview_request = request;
        let sheet = document.sheet;
        let Some(shared) = document.begin_read() else {
            wizard.preview = Preview::failed();
            wizard.refresh_examples();
            cx.notify();
            return;
        };
        let job = wizard.job();
        cx.spawn(async move |this, cx| {
            let preview = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    workbook
                        .text_to_columns_preview(sheet, &job, PREVIEW_ROWS)
                        .map(cap_preview)
                })
                .await;
            let update = this.update(cx, |this, cx| {
                this.finish_text_preview(request, preview, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while the Text to Columns preview ran");
            }
        })
        .detach();
    }

    fn finish_text_preview(
        &mut self,
        request: u64,
        preview: Result<Preview, EngineError>,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.preview_request != request {
            return;
        }
        wizard.preview = match preview {
            Ok(preview) => preview,
            Err(error) => {
                tracing::warn!(%error, "Text to Columns preview failed");
                Preview::failed()
            }
        };
        let shown = wizard.shown_columns();
        if wizard.selected_column >= shown.max(1) {
            wizard.open_list = None;
        }
        wizard.selected_column = wizard.selected_column.min(shown.saturating_sub(1));
        wizard.refresh_examples();
        cx.notify();
    }
}
