use std::path::PathBuf;

use gpui_kit::*;
use zenkai_engine::Unsupported;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace, file_job_refusal};
use crate::document::{self, FileJob};
use crate::failure::save_failure;
use crate::job_pill::LongJob;
use crate::pending_save::JobEnd;

impl Workspace {
    // Save writes no macros, so it offers another file, and asks the engine what else that one
    // lacks: the notice after the save names the same.
    pub(super) fn offer_save_without_macros(
        &mut self,
        id: WorkbookId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.get_mut(id) else {
            self.save_ended(id, false, window, cx);
            return;
        };
        let Some(shared) = document.begin_file_job(FileJob::Saving) else {
            let reason = file_job_refusal(document.file_job());
            self.notify(Severity::Warning, reason, cx);
            self.save_ended(id, false, window, cx);
            return;
        };
        let chosen = document.chosen_in_window();
        let generation = document.generation();
        let unseen = document.unseen_losses().to_vec();
        self.busy = Some(t!("busy.saving").into());
        self.start_long_job(LongJob::Saving, cx);
        cx.spawn_in(window, async move |this, cx| {
            let target = path.with_extension("xlsx");
            let lost = cx
                .background_executor()
                .spawn(async move {
                    chosen.settle(&shared);
                    document::losses_of_copy(&shared, &target, unseen)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.clear_busy(t!("busy.saving"), cx);
                this.end_long_job(LongJob::Saving, cx);
                let current = this.documents.get_mut(id).is_some_and(|document| {
                    document.end_file_job(generation);
                    document.settle_save(generation, JobEnd::Failed);
                    document.is_current(generation)
                });
                if !current {
                    if let Err(error) = lost {
                        tracing::warn!(%error, "a save of a workbook no longer open failed");
                    }
                    this.save_ended(id, false, window, cx);
                    return;
                }
                this.flush_edits(id, cx);
                match lost {
                    Ok(lost) => this.offer_save_as(id, &macros_detail(&lost), window, cx),
                    Err(error) => {
                        this.notify_failure(save_failure(&path, &error), cx);
                        this.save_ended(id, false, window, cx);
                    }
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the question of a save");
            }
        })
        .detach();
    }
}

fn macros_detail(lost: &[Unsupported]) -> String {
    let mut text = t!("save.macros_detail").to_string();
    let others: Vec<Unsupported> = lost
        .iter()
        .copied()
        .filter(|kind| *kind != Unsupported::Macros)
        .collect();
    if !others.is_empty() {
        text.push(' ');
        text.push_str(&t!("save.also_lost", list = document::labels(&others)));
    }
    text
}
