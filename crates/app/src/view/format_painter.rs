use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError};
use zenkai_grid::PainterMode;
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

use super::{Severity, Workspace};
use crate::document::Document;
use crate::format_painter::{Effect, FormatPainter, Input, Source};
use crate::toolbar::FormatPainterButton;

#[derive(Clone, Copy)]
enum PaintOutcome {
    Pending,
    Succeeded(Range),
    Failed,
}

pub(super) struct PendingPaint {
    id: WorkbookId,
    generation: u64,
    source: Source,
    target_sheet: SheetId,
    outcome: Arc<Mutex<PaintOutcome>>,
}

fn dummy_source() -> Source {
    Source {
        sheet: SheetId(0),
        range: Range::single(CellPos::default()),
    }
}

impl Workspace {
    pub(super) fn format_painter_button(&self, cx: &App) -> FormatPainterButton {
        if self.grid.read(cx).editor().is_some() {
            return FormatPainterButton::Disabled;
        }
        match self.format_painter {
            FormatPainter::Off => FormatPainterButton::Off,
            FormatPainter::Armed(_) => FormatPainterButton::Armed,
            FormatPainter::Locked(_) => FormatPainterButton::Locked,
        }
    }

    pub(super) fn sync_format_painter_grid(&mut self, cx: &mut Context<Self>) {
        let mode = match self.format_painter {
            FormatPainter::Off => PainterMode::Off,
            FormatPainter::Armed(_) => PainterMode::Armed,
            FormatPainter::Locked(_) => PainterMode::Locked,
        };
        let marquee = if self.format_painter.is_active() {
            Some(
                self.active_sheet()
                    .and_then(|sheet| self.format_painter.marquee_for(sheet)),
            )
        } else if self.clipboard_source.is_none() {
            Some(None)
        } else {
            None
        };
        self.grid.update(cx, |grid, cx| {
            grid.set_format_painter(mode, cx);
            if let Some(marquee) = marquee {
                grid.set_marquee(marquee, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn format_painter_click(
        &mut self,
        count: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.grid.read(cx).editor().is_some() {
            return;
        }
        self.step_format_painter(Input::Click(count), window, cx);
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub(super) fn format_painter_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.read(cx).editor().is_some() {
            return;
        }
        self.step_format_painter(Input::Lock, window, cx);
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub(super) fn paint_format_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.read(cx).editor().is_some() || !self.format_painter.is_active() {
            return;
        }
        let target = self.selection(cx);
        self.step_format_painter(Input::Paint(target), window, cx);
    }

    pub(super) fn paint_format_range(
        &mut self,
        target: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.grid.read(cx).editor().is_some() || !self.format_painter.is_active() {
            return;
        }
        self.step_format_painter(Input::Paint(target), window, cx);
    }

    pub(super) fn disarm_format_painter(&mut self, input: Input, cx: &mut Context<Self>) {
        if !self.format_painter.is_active() {
            return;
        }
        if matches!(
            self.format_painter.step(input, dummy_source()),
            Effect::Disarmed
        ) {
            self.sync_format_painter_grid(cx);
        }
    }

    pub(super) fn handle_format_painter_esc(&mut self, cx: &mut Context<Self>) -> bool {
        let notice_showing = self.notices.card().is_some();
        match self
            .format_painter
            .step(Input::Esc { notice_showing }, dummy_source())
        {
            Effect::Disarmed => {
                self.sync_format_painter_grid(cx);
                true
            }
            _ => false,
        }
    }

    pub(super) fn check_format_painter_source_sheet(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.format_painter.source() else {
            return;
        };
        let exists = self
            .documents
            .active()
            .is_some_and(|document| (source.sheet.0 as usize) < document.sheets.len());
        if !exists {
            self.disarm_format_painter(Input::SourceSheetDeleted, cx);
        }
    }

    pub(super) fn undo_or_redo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let structural = self
            .documents
            .active()
            .and_then(Document::workbook)
            .is_none_or(|wb| {
                if redo {
                    wb.next_redo_is_structural()
                } else {
                    wb.next_undo_is_structural()
                }
            });
        let input = if structural {
            Input::StructuralEdit
        } else {
            Input::UndoRedo
        };
        self.disarm_format_painter(input, cx);
        self.edit_keeping_format_painter(
            window,
            cx,
            move |wb| {
                if redo { wb.redo() } else { wb.undo() }
            },
        );
    }

    fn step_format_painter(&mut self, input: Input, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompts.blocks_input() {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let (doc_id, generation, sheet, read_only) = (
            document.id,
            document.generation(),
            document.sheet,
            document.read_only,
        );
        if matches!(input, Input::Paint(_)) && read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let selection = Source {
            sheet,
            range: self.selection(cx),
        };
        let target = match input {
            Input::Paint(range) => Some(range),
            _ => None,
        };
        match self.format_painter.step(input, selection) {
            Effect::None | Effect::DismissNotice | Effect::PropagateEsc => {}
            Effect::Armed { clear_clipboard } => {
                if clear_clipboard {
                    self.clipboard_source = None;
                }
                self.sync_format_painter_grid(cx);
            }
            Effect::Disarmed => {
                self.sync_format_painter_grid(cx);
            }
            Effect::PastSheetEdge => {
                self.notify(
                    Severity::Warning,
                    t!("notice.format_painter_past_sheet_edge"),
                    cx,
                );
            }
            Effect::Paint { source, painted } => {
                let target = target.unwrap_or(painted);
                let outcome = Arc::new(Mutex::new(PaintOutcome::Pending));
                let job_outcome = Arc::clone(&outcome);
                let queued = self.edit_keeping_format_painter(window, cx, move |wb| {
                    let result = wb.paint_format(source.sheet, source.range, sheet, target);
                    let mut slot = job_outcome.lock().unwrap_or_else(PoisonError::into_inner);
                    *slot = match result {
                        Ok(actual) => PaintOutcome::Succeeded(actual),
                        Err(_) => PaintOutcome::Failed,
                    };
                    result.map(|_| ())
                });
                if queued {
                    self.pending_paints.push(PendingPaint {
                        id: doc_id,
                        generation,
                        source,
                        target_sheet: sheet,
                        outcome,
                    });
                }
            }
        }
    }

    pub(super) fn finish_pending_paints(
        &mut self,
        id: WorkbookId,
        generation: u64,
        shown: bool,
        cx: &mut Context<Self>,
    ) {
        let mut remaining = Vec::new();
        for entry in std::mem::take(&mut self.pending_paints) {
            if entry.id != id {
                if self
                    .documents
                    .get(entry.id)
                    .is_some_and(|doc| doc.generation() == entry.generation)
                {
                    remaining.push(entry);
                }
                continue;
            }
            if entry.generation != generation {
                continue;
            }
            let outcome = *entry.outcome.lock().unwrap_or_else(PoisonError::into_inner);
            match outcome {
                PaintOutcome::Pending => remaining.push(entry),
                PaintOutcome::Failed => {}
                PaintOutcome::Succeeded(painted) => {
                    self.last_style = None;
                    if self.format_painter.source() == Some(entry.source) {
                        self.format_painter
                            .step(Input::PaintSucceeded, dummy_source());
                        if shown {
                            self.sync_format_painter_grid(cx);
                        }
                    }
                    if shown && self.active_sheet() == Some(entry.target_sheet) {
                        self.grid
                            .update(cx, |grid, cx| grid.select(painted.start, painted.end, cx));
                    }
                }
            }
        }
        self.pending_paints = remaining;
    }

    pub(super) fn notify_edit_error(&mut self, error: &EngineError, cx: &mut Context<Self>) {
        match error {
            EngineError::PastSheetEdge => {
                self.notify(
                    Severity::Warning,
                    t!("notice.format_painter_past_sheet_edge"),
                    cx,
                );
            }
            other => self.notify(Severity::Error, other.to_string(), cx),
        }
    }
}
