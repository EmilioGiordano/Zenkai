use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, FormulaTooBig};
use zenkai_grid::PainterMode;
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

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
                grid.set_marquee(marquee.as_slice(), cx);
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
        let replaces_source = !self.format_painter.is_active() || count >= 2;
        let Some(selection) = self.painter_selection(replaces_source, cx) else {
            return;
        };
        self.step_format_painter(Input::Click { count, selection }, window, cx);
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub(super) fn format_painter_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.read(cx).editor().is_some() {
            return;
        }
        let replaces_source = !self.format_painter.is_active();
        let Some(selection) = self.painter_selection(replaces_source, cx) else {
            return;
        };
        self.step_format_painter(Input::Lock(selection), window, cx);
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub(super) fn paint_format_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid.read(cx).editor().is_some() || !self.format_painter.is_active() {
            return;
        }
        let Some(target) = self.single_area(cx) else {
            return;
        };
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
        if matches!(self.format_painter.step(input), Effect::Disarmed) {
            self.sync_format_painter_grid(cx);
        }
    }

    pub(super) fn handle_format_painter_esc(&mut self, cx: &mut Context<Self>) -> bool {
        match self.format_painter.step(Input::Esc) {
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
        // An edit queued for it would mark a saved workbook as modified.
        if self
            .documents
            .active()
            .is_some_and(|document| document.has_no_step(redo))
        {
            return;
        }
        // Excel takes no step back while a cell is typed in. One that changes the sheets would
        // drop the text with the editor.
        if self.user_is_editing(cx) {
            self.notify(Severity::Warning, t!("notice.undo_while_typing"), cx);
            return;
        }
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
        let slot = super::error_convert::UndoSlot::new();
        let mark = self
            .documents
            .active()
            .map(|document| (document.id, document.edit_mark()));
        let edit_slot = slot.clone();
        let undoing_insert = if redo {
            None
        } else {
            self.prepare_undoing_insert(cx)
        };
        let undone = undoing_insert
            .as_ref()
            .map(|undoing| std::sync::Arc::clone(&undoing.undone));
        let queued = self.edit_keeping_format_painter(window, cx, move |wb| {
            if redo { wb.redo() } else { wb.undo() }?;
            if let Some(undone) = undone {
                undone.store(true, std::sync::atomic::Ordering::Release);
            }
            edit_slot.fill(wb.take_transient_undo_step());
            Ok(())
        });
        if queued {
            if undoing_insert.is_some() {
                self.undoing_insert = undoing_insert;
            }
            self.undo_transient = mark.map(|(id, mark)| (id, mark, slot));
        }
    }

    // An active painter that is only being disarmed or locked keeps its own source, so
    // several selected areas do not refuse what never reads the selection.
    fn painter_selection(
        &mut self,
        replaces_source: bool,
        cx: &mut Context<Self>,
    ) -> Option<Source> {
        if !replaces_source && let Some(source) = self.format_painter.source() {
            return Some(source);
        }
        let range = self.single_area(cx)?;
        let sheet = self.documents.active()?.sheet;
        Some(Source { sheet, range })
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
        let target = match input {
            Input::Paint(range) => Some(range),
            _ => None,
        };
        match self.format_painter.step(input) {
            Effect::None => {}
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
                let Some((from, to)) = self
                    .documents
                    .get(doc_id)
                    .map(|document| (document.place_of(source.sheet), document.place_of(sheet)))
                else {
                    return;
                };
                let queued = self.edit_keeping_format_painter(window, cx, move |wb| {
                    let places = from.now(wb).and_then(|from| Ok((from, to.now(wb)?)));
                    let result = places
                        .and_then(|(from, to)| wb.paint_format(from, source.range, to, target));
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
        let active = self.documents.active_id();
        for entry in std::mem::take(&mut self.pending_paints) {
            let resolution = resolve_pending_paint(
                &entry,
                (id, generation),
                self.format_painter,
                active,
                |document| self.documents.get(document).map(Document::generation),
            );
            match resolution {
                Resolution::Keep => remaining.push(entry),
                Resolution::Drop => {}
                Resolution::Applied {
                    painted,
                    advance_painter,
                } => {
                    self.last_style = None;
                    if advance_painter {
                        self.format_painter.step(Input::PaintSucceeded);
                        self.sync_format_painter_grid(cx);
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
        match warning_notice(error) {
            Some(text) => self.notify(Severity::Warning, text, cx),
            None => self.notify(Severity::Error, error.to_string(), cx),
        }
    }
}

pub(super) fn edit_error_text(error: &EngineError) -> String {
    warning_notice(error).map_or_else(|| error.to_string(), str::to_string)
}

fn warning_notice(error: &EngineError) -> Option<&'static str> {
    match error {
        EngineError::PastSheetEdge => Some(t!("notice.format_painter_past_sheet_edge")),
        EngineError::PaintPatternNotSupported => {
            Some(t!("notice.format_painter_pattern_not_supported"))
        }
        EngineError::PaintTooManyCells => Some(t!("notice.format_painter_too_many_cells")),
        EngineError::FillTooManyCells => Some(t!("notice.fill_too_many_cells")),
        EngineError::StyleTooManyCells => Some(t!("notice.style_too_many_cells")),
        EngineError::SortTooManyCells => Some(t!("notice.sort_too_many_cells")),
        EngineError::NotesCannotMove => Some(t!("notice.notes_cannot_move")),
        EngineError::NotesUnreadable => Some(t!("note.unreadable")),
        EngineError::NotesNotSaved => Some(t!("note.not_saved")),
        EngineError::NotesBesideControls => Some(t!("note.beside_controls")),
        EngineError::NoteExists => Some(t!("note.exists")),
        EngineError::NoteGone => Some(t!("note.cell_gone")),
        EngineError::LinksCannotMove => Some(t!("notice.links_cannot_move")),
        EngineError::LinkWouldSplit(_) => Some(t!("notice.link_would_split")),
        EngineError::FilteredPaste => Some(t!("filter.paste_refused")),
        EngineError::UnknownSheet(_) => Some(t!("notice.edit_sheet_gone")),
        EngineError::PartOfArray => Some(t!("notice.part_of_array")),
        EngineError::ArrayCellsKept => Some(t!("notice.array_cells_kept")),
        EngineError::DataTableFunction => Some(t!("notice.data_table_function")),
        EngineError::MergedCells(_) => Some(t!("notice.merged_cells")),
        EngineError::CellsPastEnd => Some(t!("notice.insert_past_end")),
        EngineError::InsertCopiesTooMuch => Some(t!("notice.insert_copies_too_much")),
        EngineError::ClearKeepsTooMuch => Some(t!("notice.clear_keeps_too_much")),
        EngineError::BadSheetName => Some(t!("notice.bad_sheet_name")),
        EngineError::SheetNameTaken => Some(t!("notice.sheet_name_taken")),
        EngineError::FormatCodeTooLong => Some(t!("notice.format_code_too_long")),
        EngineError::BadFormatCode(_) => Some(t!("notice.invalid_number_format")),
        EngineError::TooManyRuleAreas => Some(t!("condfmt.too_many_areas")),
        EngineError::FormulaTooBig(FormulaTooBig::Long(_)) => Some(t!("notice.formula_too_long")),
        EngineError::FormulaTooBig(FormulaTooBig::Deep(_)) => Some(t!("notice.formula_too_deep")),
        EngineError::TooManyIgnoredErrors => Some(t!("error_checking.too_many_ignored")),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Resolution {
    Keep,
    Drop,
    Applied {
        painted: Range,
        advance_painter: bool,
    },
}

// The painter is disarmed whenever the active workbook changes, so an armed painter always
// belongs to the active workbook: a paint finishing in another one never touches it.
fn resolve_pending_paint(
    entry: &PendingPaint,
    finished: (WorkbookId, u64),
    painter: FormatPainter,
    active: Option<WorkbookId>,
    generation_of: impl FnOnce(WorkbookId) -> Option<u64>,
) -> Resolution {
    let (finished_id, finished_generation) = finished;
    if entry.id != finished_id {
        return if generation_of(entry.id) == Some(entry.generation) {
            Resolution::Keep
        } else {
            Resolution::Drop
        };
    }
    if entry.generation != finished_generation {
        return Resolution::Drop;
    }
    let outcome = *entry.outcome.lock().unwrap_or_else(PoisonError::into_inner);
    match outcome {
        PaintOutcome::Pending => Resolution::Keep,
        PaintOutcome::Failed => Resolution::Drop,
        PaintOutcome::Succeeded(painted) => Resolution::Applied {
            painted,
            advance_painter: active == Some(entry.id) && painter.source() == Some(entry.source),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use zenkai_engine::{EngineError, FormulaTooBig};
    use zenkai_i18n::t;
    use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

    use super::{PaintOutcome, PendingPaint, Resolution, resolve_pending_paint, warning_notice};
    use crate::format_painter::{FormatPainter, Source};

    const DOCUMENT: WorkbookId = WorkbookId(1);
    const OTHER_DOCUMENT: WorkbookId = WorkbookId(2);
    const GENERATION: u64 = 7;

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn source() -> Source {
        Source {
            sheet: SheetId(0),
            range: range("A1:B2"),
        }
    }

    fn entry(outcome: PaintOutcome) -> PendingPaint {
        PendingPaint {
            id: DOCUMENT,
            generation: GENERATION,
            source: source(),
            target_sheet: SheetId(0),
            outcome: Arc::new(Mutex::new(outcome)),
        }
    }

    fn resolve(
        entry: &PendingPaint,
        finished: (WorkbookId, u64),
        painter: FormatPainter,
        active: Option<WorkbookId>,
    ) -> Resolution {
        resolve_pending_paint(entry, finished, painter, active, |document| {
            (document == DOCUMENT).then_some(GENERATION)
        })
    }

    fn applied(painter: FormatPainter, active: Option<WorkbookId>) -> Resolution {
        resolve(
            &entry(PaintOutcome::Succeeded(range("D4:G7"))),
            (DOCUMENT, GENERATION),
            painter,
            active,
        )
    }

    fn applied_with(advance_painter: bool) -> Resolution {
        Resolution::Applied {
            painted: range("D4:G7"),
            advance_painter,
        }
    }

    #[test]
    fn a_succeeded_paint_advances_the_painter_armed_on_its_source_in_the_same_workbook() {
        assert_eq!(
            applied(FormatPainter::Armed(source()), Some(DOCUMENT)),
            applied_with(true)
        );
        assert_eq!(
            applied(FormatPainter::Locked(source()), Some(DOCUMENT)),
            applied_with(true)
        );
    }

    #[test]
    fn a_succeeded_paint_leaves_a_painter_armed_on_another_source_or_off() {
        let elsewhere = Source {
            sheet: SheetId(0),
            range: range("C3"),
        };
        for painter in [FormatPainter::Armed(elsewhere), FormatPainter::Off] {
            assert_eq!(applied(painter, Some(DOCUMENT)), applied_with(false));
        }
    }

    #[test]
    fn a_paint_finishing_in_another_workbook_never_advances_a_painter_armed_on_the_same_range() {
        assert_eq!(
            applied(FormatPainter::Armed(source()), Some(OTHER_DOCUMENT)),
            applied_with(false)
        );
        assert_eq!(
            applied(FormatPainter::Armed(source()), None),
            applied_with(false)
        );
    }

    #[test]
    fn a_failed_paint_drops_the_entry_without_advancing_the_painter() {
        assert_eq!(
            resolve(
                &entry(PaintOutcome::Failed),
                (DOCUMENT, GENERATION),
                FormatPainter::Armed(source()),
                Some(DOCUMENT),
            ),
            Resolution::Drop
        );
    }

    #[test]
    fn a_pending_paint_keeps_its_entry() {
        assert_eq!(
            resolve(
                &entry(PaintOutcome::Pending),
                (DOCUMENT, GENERATION),
                FormatPainter::Armed(source()),
                Some(DOCUMENT),
            ),
            Resolution::Keep
        );
    }

    #[test]
    fn a_stale_generation_drops_the_entry_whatever_the_outcome() {
        for outcome in [
            PaintOutcome::Pending,
            PaintOutcome::Failed,
            PaintOutcome::Succeeded(range("D4")),
        ] {
            assert_eq!(
                resolve(
                    &entry(outcome),
                    (DOCUMENT, GENERATION + 1),
                    FormatPainter::Armed(source()),
                    Some(DOCUMENT),
                ),
                Resolution::Drop
            );
        }
    }

    #[test]
    fn an_entry_of_another_workbook_waits_while_its_generation_is_current() {
        let waiting = entry(PaintOutcome::Succeeded(range("D4")));
        assert_eq!(
            resolve(
                &waiting,
                (OTHER_DOCUMENT, 99),
                FormatPainter::Armed(source()),
                Some(OTHER_DOCUMENT),
            ),
            Resolution::Keep
        );
    }

    #[test]
    fn an_entry_of_a_gone_or_changed_workbook_is_dropped() {
        let waiting = entry(PaintOutcome::Pending);
        let gone = resolve_pending_paint(
            &waiting,
            (OTHER_DOCUMENT, 99),
            FormatPainter::Off,
            None,
            |_| None,
        );
        assert_eq!(gone, Resolution::Drop);
        let changed = resolve_pending_paint(
            &waiting,
            (OTHER_DOCUMENT, 99),
            FormatPainter::Off,
            None,
            |_| Some(GENERATION + 1),
        );
        assert_eq!(changed, Resolution::Drop);
    }

    #[test]
    fn every_edit_refusal_has_its_own_localized_notice() {
        let cases = [
            (
                EngineError::PastSheetEdge,
                t!("notice.format_painter_past_sheet_edge"),
            ),
            (
                EngineError::PaintPatternNotSupported,
                t!("notice.format_painter_pattern_not_supported"),
            ),
            (
                EngineError::PaintTooManyCells,
                t!("notice.format_painter_too_many_cells"),
            ),
            (
                EngineError::FillTooManyCells,
                t!("notice.fill_too_many_cells"),
            ),
            (
                EngineError::StyleTooManyCells,
                t!("notice.style_too_many_cells"),
            ),
            (
                EngineError::SortTooManyCells,
                t!("notice.sort_too_many_cells"),
            ),
            (EngineError::NotesCannotMove, t!("notice.notes_cannot_move")),
            (EngineError::NotesUnreadable, t!("note.unreadable")),
            (EngineError::NotesNotSaved, t!("note.not_saved")),
            (EngineError::NotesBesideControls, t!("note.beside_controls")),
            (EngineError::NoteExists, t!("note.exists")),
            (EngineError::NoteGone, t!("note.cell_gone")),
            (EngineError::LinksCannotMove, t!("notice.links_cannot_move")),
            (
                EngineError::LinkWouldSplit(range("A1:A2")),
                t!("notice.link_would_split"),
            ),
            (EngineError::FilteredPaste, t!("filter.paste_refused")),
            (EngineError::PartOfArray, t!("notice.part_of_array")),
            (EngineError::ArrayCellsKept, t!("notice.array_cells_kept")),
            (
                EngineError::DataTableFunction,
                t!("notice.data_table_function"),
            ),
            (
                EngineError::ClearKeepsTooMuch,
                t!("notice.clear_keeps_too_much"),
            ),
            (
                EngineError::MergedCells(Range::single(CellPos::default())),
                t!("notice.merged_cells"),
            ),
            (EngineError::CellsPastEnd, t!("notice.insert_past_end")),
            (
                EngineError::InsertCopiesTooMuch,
                t!("notice.insert_copies_too_much"),
            ),
            (EngineError::BadSheetName, t!("notice.bad_sheet_name")),
            (EngineError::SheetNameTaken, t!("notice.sheet_name_taken")),
            (
                EngineError::FormatCodeTooLong,
                t!("notice.format_code_too_long"),
            ),
            (
                EngineError::BadFormatCode(String::new()),
                t!("notice.invalid_number_format"),
            ),
            (EngineError::TooManyRuleAreas, t!("condfmt.too_many_areas")),
            (
                EngineError::FormulaTooBig(FormulaTooBig::Long(9_000)),
                t!("notice.formula_too_long"),
            ),
            (
                EngineError::FormulaTooBig(FormulaTooBig::Deep(300)),
                t!("notice.formula_too_deep"),
            ),
        ];
        for (error, notice) in cases {
            let shown = warning_notice(&error).unwrap();
            assert_eq!(shown, notice);
            assert_ne!(shown, error.to_string());
        }
        assert!(warning_notice(&EngineError::Cancelled).is_none());
    }
}
