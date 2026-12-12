use std::sync::Arc;

use gpui_kit::*;
use zenkai_engine::{Engine, Orientation};
use zenkai_types::Range;

use super::Workspace;
use super::paste_special_run::{CancelPaste, PasteKind, Pasting};
use super::remove_duplicates::Origin;
use crate::internal_clip::InternalClip;
use crate::internal_clip::special::{Merges, is_whole_line};
use crate::paste_special::State;

// The engine's own limit on a fill; past it the engine refuses, and a paste must not.
const MAX_FILL_CELLS: u64 = 1_000_000;

impl Workspace {
    // Fill is only ever an addition: whatever cannot be filled (a cut, a whole line, a
    // selection that is not a multiple, merged cells, a fill past the limit, a busy workbook) is pasted once.
    pub(super) fn tiled_target(&self, clip: &InternalClip, selection: Range) -> Option<Range> {
        if clip.cut
            || selection.cell_count() <= 1
            || is_whole_line(selection)
            || self.paste_run.is_some()
        {
            return None;
        }
        let document = self.documents.active()?;
        let sheet = document.sheet;
        let (source_merged, target_merged, used_end) = {
            let workbook = document.workbook()?;
            (
                workbook.merged(clip.sheet),
                workbook.merged(sheet),
                workbook.used_end(sheet),
            )
        };
        let merges = Merges {
            source: &source_merged,
            target: &target_merged,
        };
        clip.special_target(sheet, selection, used_end, Orientation::AsCopied, merges)
            .ok()
            .flatten()
            .filter(|target| target.cell_count() <= MAX_FILL_CELLS)
    }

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
        let pasting = Pasting {
            origin,
            state: State::new(false),
            kind: PasteKind::Plain,
            clip,
            target,
            runs: vec![target],
            cancel: CancelPaste::default(),
        };
        self.begin_paste_special(pasting, window, cx);
    }
}
