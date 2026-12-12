use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{Engine, Orientation};
use zenkai_i18n::t;
use zenkai_types::Range;

use super::paste_special_dialog::refusal_text;
use super::paste_special_run::{CancelPaste, Pasting};
use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Merges, Refusal};
use crate::paste_special::State;

// Where a plain Paste of a copy lands over a selection of several cells.
pub(super) enum Tiling {
    // Once, from the first cell, as over a single cell.
    Once,
    // Over this range: one copied cell fills it, a block repeats across it.
    Over(Range),
    // Nothing to write; the reason, if any, is already on the status bar.
    Stop,
}

impl Workspace {
    // Excel's rule: a copy fills a selection that holds it a whole number of times in both
    // directions, and any other selection takes it once. A cut is never repeated.
    pub(super) fn tiling_of(
        &mut self,
        clip: &InternalClip,
        selection: Range,
        cx: &mut Context<Self>,
    ) -> Tiling {
        if clip.cut || selection.cell_count() <= 1 {
            return Tiling::Once;
        }
        let Some(document) = self.documents.active() else {
            return Tiling::Stop;
        };
        let sheet = document.sheet;
        let facts = document.workbook().map(|workbook| {
            (
                workbook.merged(clip.sheet),
                workbook.merged(sheet),
                workbook.used_end(sheet),
            )
        });
        let Some((source_merged, target_merged, used_end)) = facts else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return Tiling::Stop;
        };
        let merges = Merges {
            source: &source_merged,
            target: &target_merged,
        };
        match clip.special_target(sheet, selection, used_end, Orientation::AsCopied, merges) {
            Ok(Some(target)) => Tiling::Over(target),
            Ok(None) => Tiling::Stop,
            Err(Refusal::Shape { .. }) => Tiling::Once,
            Err(refusal) => {
                self.notify(Severity::Warning, refusal_text(refusal), cx);
                Tiling::Stop
            }
        }
    }

    // The tiling is Paste Special's own, with its defaults: everything, as copied, no
    // operation. It runs the same way, so a large fill can be cancelled with Esc.
    pub(super) fn paste_tiled(
        &mut self,
        clip: Arc<InternalClip>,
        target: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let origin = Origin::of(document, self.grid.read(cx).selection());
        self.clipboard_source = Some(clip.clone());
        if self.paste_run.is_some() {
            return;
        }
        let pasting = Pasting {
            origin,
            state: State::new(false),
            clip,
            target,
            runs: vec![target],
            cancel: CancelPaste::default(),
        };
        self.begin_paste_special(pasting, window, cx);
    }
}
