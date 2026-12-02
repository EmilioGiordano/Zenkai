use gpui_kit::*;
use zenkai_engine::{EngineError, Preset, RulePreview};
use zenkai_types::{CellPos, Range};

use super::Workspace;
use super::condfmt::{CondFmt, PreviewNote};
use crate::condfmt::{build_rule, preview::StylePreview};
use crate::document::Document;

impl Workspace {
    pub(super) fn request_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        let (first, second) = dialog.texts(cx);
        let snapshot = (first, second, dialog.preset, dialog.unique);
        if dialog.preview_snapshot.as_ref() == Some(&snapshot) {
            return;
        }
        dialog.preview_snapshot = Some(snapshot);
        self.refresh_condfmt_preview(cx);
    }

    pub(super) fn refresh_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        self.update_condfmt_preview(cx);
        self.fetch_cells(crate::refresh::CellsRefresh::Merge, cx);
        cx.notify();
    }

    fn evaluate_condfmt_preview(
        &self,
        shown: Option<Range>,
        cx: &App,
    ) -> Option<Result<RulePreview, EngineError>> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        let document = self.documents.active()?;
        if !dialog.origin.is_current(document) {
            return None;
        }
        let (first, second) = dialog.texts(cx);
        let rule = build_rule(dialog.kind, &first, &second, dialog.unique);
        let mut workbook = document.workbook_mut()?;
        Some(workbook.preview_highlight_rule(
            dialog.origin.sheet,
            &dialog.selection,
            &rule,
            dialog.preset,
            shown.unwrap_or(dialog.selection[0]),
        ))
    }

    // Reads the rule over the cells the grid draws, so it runs again when they change.
    pub(super) fn update_condfmt_preview(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.condfmt, CondFmt::Dialog(_)) {
            return;
        }
        let shown = self
            .grid
            .read(cx)
            .cached_ranges()
            .into_iter()
            .reduce(union_ranges);
        let Some(outcome) = self.evaluate_condfmt_preview(shown, cx) else {
            return;
        };
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        match outcome {
            Ok(RulePreview::Cells(cells)) => {
                dialog.preview = cells;
                dialog.preview_note = PreviewNote::Live;
            }
            Ok(RulePreview::TooManyCells) => {
                dialog.preview.clear();
                dialog.preview_note = PreviewNote::TooMany;
            }
            Err(error) => {
                tracing::debug!(%error, "no live preview for the rule");
                dialog.preview.clear();
                dialog.preview_note = PreviewNote::Unavailable;
            }
        }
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

    pub(super) fn step_condfmt_preset(&mut self, delta: isize, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let at = Preset::ALL
            .iter()
            .position(|preset| *preset == dialog.preset)
            .unwrap_or(0);
        let next = at
            .saturating_add_signed(delta)
            .min(Preset::ALL.len().saturating_sub(1));
        self.pick_condfmt_preset(Preset::ALL[next], cx);
    }

    pub(super) fn pick_condfmt_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        dialog.preset = preset;
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn pick_condfmt_unique(&mut self, unique: bool, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &mut self.condfmt else {
            return;
        };
        dialog.unique = unique;
        self.request_condfmt_preview(cx);
        cx.notify();
    }

    pub(super) fn toggle_condfmt_unique(&mut self, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        let unique = dialog.unique;
        self.pick_condfmt_unique(!unique, cx);
    }
}

fn union_ranges(first: Range, second: Range) -> Range {
    Range::new(
        CellPos::new(
            first.start.row.min(second.start.row),
            first.start.col.min(second.start.col),
        ),
        CellPos::new(
            first.end.row.max(second.end.row),
            first.end.col.max(second.end.col),
        ),
    )
}
