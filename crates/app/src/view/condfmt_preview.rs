use gpui_kit::*;
use zenkai_engine::{Preset, Repeats};
use zenkai_types::Range;

use super::Workspace;
use super::condfmt::{CondFmt, PreviewNote};
use crate::condfmt::build_rule;
use crate::condfmt::preview::{Computed, StylePreview, compute};
use crate::document::Document;

// What the preview was last computed from: the same key means the same cells, so a cell
// refresh that changes none of it runs nothing.
#[derive(Clone, PartialEq)]
pub(super) struct PreviewKey {
    generation: u64,
    shown: Vec<Range>,
    first: String,
    second: String,
    preset: Preset,
    repeats: Repeats,
}

impl Workspace {
    pub(super) fn request_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        if self.update_condfmt_preview(cx) {
            self.fetch_cells(crate::refresh::CellsRefresh::Merge, cx);
            cx.notify();
        }
    }

    // Reads the rule over the cells the grid caches; true when the preview was recomputed.
    pub(super) fn update_condfmt_preview(&mut self, cx: &mut Context<Self>) -> bool {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return false;
        };
        let Some(document) = self.documents.active() else {
            return false;
        };
        if !dialog.origin.is_current(document) {
            return false;
        }
        let (first, second) = dialog.texts(cx);
        let key = PreviewKey {
            generation: document.generation(),
            shown: self.grid.read(cx).cached_ranges(),
            first,
            second,
            preset: dialog.preset,
            repeats: dialog.repeats,
        };
        if dialog.preview_key.as_ref() == Some(&key) {
            return false;
        }
        if let Some(readers) = self.stats_jobs.hold() {
            cx.spawn(async move |this, cx| {
                readers.left().await;
                let update = this.update(cx, |this, cx| {
                    this.request_condfmt_preview(cx);
                    this.release_stats(cx);
                });
                if let Err(error) = update {
                    tracing::debug!(%error, "workspace closed before a rule was previewed");
                }
            })
            .detach();
            return false;
        }
        let rule = build_rule(dialog.kind, &key.first, &key.second, key.repeats);
        let Some(mut workbook) = document.workbook_mut() else {
            return false;
        };
        let computed = compute(
            &mut workbook,
            dialog.origin.sheet,
            &dialog.selection,
            &rule,
            key.preset,
            &key.shown,
        );
        drop(workbook);
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return false;
        };
        dialog.preview_key = Some(key);
        match computed {
            Computed::Cells(cells) => {
                dialog.preview = cells;
                dialog.preview_note = PreviewNote::Live;
            }
            Computed::TooMany => {
                dialog.preview.clear();
                dialog.preview_note = PreviewNote::TooMany;
            }
            Computed::Unavailable => {
                dialog.preview.clear();
                dialog.preview_note = PreviewNote::Unavailable;
            }
            Computed::Unchanged => {}
        }
        true
    }

    pub(super) fn condfmt_preview_cells(&self, document: &Document) -> Option<StylePreview> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        if !dialog.origin.is_current(document) || dialog.preview.is_empty() {
            return None;
        }
        Some(StylePreview {
            cells: dialog.preview.clone(),
        })
    }
}
