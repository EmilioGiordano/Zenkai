use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use gpui_kit::*;
use zenkai_engine::{Loss, Operation};
use zenkai_i18n::t;
use zenkai_types::{Range, WorkbookId};

use super::Workspace;
use super::remove_duplicates::Origin;
use crate::document::EditMark;
use crate::internal_clip::InternalClip;
use crate::job_pill::LongJob;
use crate::paste_special::State;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PasteKind {
    Special,
    Plain,
}

pub(super) type CancelPaste = Arc<AtomicBool>;

// What an OK on the dialog set going. The state and the copy are kept so that a Cancel in the
// warning brings the dialog back as it was.
pub(super) struct Pasting {
    pub(super) origin: Origin,
    pub(super) state: State,
    pub(super) kind: PasteKind,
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
pub(super) enum Finished {
    Written { text_left: u64 },
    Changed(Vec<Loss>),
    Cancelled,
    Failed,
}

pub(super) type Outcome = Arc<Mutex<Option<Finished>>>;

pub(super) enum Stage {
    Checking,
    Alert(Alert),
    Writing { outcome: Outcome, mark: EditMark },
}

impl Pasting {
    pub(super) fn cancelled_text(&self) -> &'static str {
        match self.kind {
            PasteKind::Special => t!("notice.paste_special_cancelled"),
            PasteKind::Plain => t!("notice.paste_cancelled"),
        }
    }
}

pub(super) struct PasteRun {
    pub(super) pasting: Pasting,
    pub(super) stage: Stage,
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

    pub(super) fn cancel_paste_special(&mut self, cx: &mut Context<Self>) {
        if self.paste_special_running()
            && let Some(run) = &self.paste_run
        {
            run.pasting.cancel.store(true, Ordering::SeqCst);
            cx.notify();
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
