use std::sync::{Arc, Mutex, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, NumberTextOutcome, NumberTextScan};
use zenkai_grid::{Grid, HighContrast};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

use super::{Severity, Workspace};
use crate::actions::{
    CancelConvert, CloseErrorOptions, ConvertToNumber, IgnoreError, OpenErrorOptions,
};
use crate::document::{self, Document, EditMark};
use crate::job_pill::{LongJob, SHOW_AFTER};
use crate::keymap;

const BACKGROUND_CELLS: u64 = 10_000;
const TAG_SIZE: f32 = 14.0;

pub(super) struct Conversion {
    pub(super) document: WorkbookId,
    pub(super) sheet: SheetId,
    pub(super) slot: ConversionSlot,
    pub(super) mark: EditMark,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) request: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConversionOutcome {
    Waiting,
    Converted(NumberTextOutcome),
    Ignored(usize),
    Failed,
}

#[derive(Clone)]
pub(super) struct ConversionSlot(Arc<Mutex<ConversionOutcome>>);

impl ConversionSlot {
    pub(super) fn new() -> ConversionSlot {
        ConversionSlot(Arc::new(Mutex::new(ConversionOutcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: ConversionOutcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> ConversionOutcome {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
pub(super) struct UndoSlot(Arc<Mutex<Option<bool>>>);

impl UndoSlot {
    pub(super) fn new() -> UndoSlot {
        UndoSlot(Arc::new(Mutex::new(None)))
    }

    pub(super) fn fill(&self, transient: bool) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(transient);
    }

    pub(super) fn take(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or(false)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Settled {
    Pending,
    Silent,
    Converted(NumberTextOutcome),
    Ignored(usize),
}

impl Settled {
    fn wrote_nothing(&self) -> bool {
        match self {
            Settled::Converted(outcome) => outcome.converted == 0 && outcome.skipped() == 0,
            Settled::Ignored(count) => *count == 0,
            Settled::Pending | Settled::Silent => true,
        }
    }
}

pub(super) fn settle(outcome: ConversionOutcome, edits_still_queued: bool) -> Settled {
    match outcome {
        ConversionOutcome::Converted(outcome) => Settled::Converted(outcome),
        ConversionOutcome::Ignored(count) => Settled::Ignored(count),
        ConversionOutcome::Waiting if edits_still_queued => Settled::Pending,
        ConversionOutcome::Waiting | ConversionOutcome::Failed => Settled::Silent,
    }
}

pub(super) fn conversion_report(outcome: &NumberTextOutcome) -> (Severity, String) {
    if outcome.converted == 0 && outcome.skipped() == 0 {
        return (Severity::Info, t!("error_checking.none_found").to_string());
    }
    let mut text = if outcome.converted == 0 {
        t!("error_checking.nothing_converted").to_string()
    } else {
        let converted = t!("error_checking.converted", count = outcome.converted);
        t!("error_checking.result", converted = converted)
    };
    let mut kept = Vec::new();
    if outcome.kept_zeros > 0 {
        kept.push(t!("error_checking.kept_zeros", count = outcome.kept_zeros));
    }
    if outcome.kept_long > 0 {
        kept.push(t!("error_checking.kept_long", count = outcome.kept_long));
    }
    if outcome.ambiguous > 0 {
        kept.push(t!("error_checking.kept_ambiguous", count = outcome.ambiguous));
    }
    if !kept.is_empty() {
        text.push(' ');
        text.push_str(&t!("error_checking.kept_as_text", list = kept.join(", ")));
    }
    if outcome.merged > 0 {
        text.push(' ');
        text.push_str(&t!("error_checking.kept_merged", count = outcome.merged));
    }
    if outcome.converted == 0 {
        text.push(' ');
        text.push_str(t!("error_checking.ignore_hint"));
    }
    if outcome.converted > 0 && outcome.hidden {
        text.push(' ');
        text.push_str(t!("error_checking.result_hidden"));
    }
    let severity = if outcome.converted > 0 && outcome.skipped() == 0 {
        Severity::Info
    } else {
        Severity::Warning
    };
    (severity, text)
}

pub(super) fn ignore_report(count: usize) -> String {
    t!("error_checking.ignored", count = count as u64)
}

// The cell the error tag sits on: the flagged active cell, else the first flagged
// cell of the selection that is on screen, so a whole column still converts.
pub(super) fn error_tag_at(
    grid: &Grid,
    workbook: &zenkai_engine::Workbook,
    sheet: SheetId,
) -> Option<CellPos> {
    let selection = grid.selection();
    if workbook.number_text_flag(sheet, selection.active) {
        return Some(selection.active);
    }
    let range = selection.range();
    let cached = grid.cached_ranges();
    cached
        .iter()
        .flat_map(Range::positions)
        .find(|pos| range.contains(*pos) && workbook.number_text_flag(sheet, *pos))
}

impl Workspace {
    pub(super) fn error_tag_cell(&self, cx: &App) -> Option<CellPos> {
        let document = self.documents.sheet_on_screen()?;
        let grid = self.grid.read(cx);
        let workbook = document.workbook()?;
        error_tag_at(grid, &workbook, document.sheet)
    }

    // What the status bar names after the sheet and selection: the flag on the
    // active cell, with the ignored form when its error is ignored.
    pub(super) fn error_status(&self, cx: &App) -> Option<String> {
        let document = self.documents.sheet_on_screen()?;
        let active = self.grid.read(cx).selection().active;
        let workbook = document.workbook()?;
        let sheet = document.sheet;
        let ignored = workbook.number_text_ignored(sheet, active);
        if !ignored && !workbook.number_text_flag(sheet, active) {
            return None;
        }
        let name = document
            .sheets
            .iter()
            .find(|info| info.id == sheet)
            .map(|info| info.name.clone())
            .unwrap_or_default();
        let flag = match ignored {
            true => t!("error_checking.number_as_text_ignored"),
            false => t!("error_checking.number_as_text"),
        };
        Some(format!("{name}   {active}   {flag}"))
    }

    pub(super) fn open_error_options(
        &mut self,
        _: &OpenErrorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.user_is_editing(cx) {
            return;
        }
        if self.conversion.is_some() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        if self.error_tag_cell(cx).is_none() {
            self.notify(Severity::Info, t!("error_checking.none_found"), cx);
            return;
        }
        self.error_menu = self.error_tag_cell(cx);
        window.focus(&self.error_focus, cx);
        cx.notify();
    }

    pub(super) fn close_error_options(
        &mut self,
        _: &CloseErrorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.error_menu.take().is_some() {
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    fn close_error_menu(&mut self, cx: &mut Context<Self>) {
        if self.error_menu.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn convert_to_number(
        &mut self,
        _: &ConvertToNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_error_menu(cx);
        self.start_conversion(window, cx);
    }

    pub(super) fn ignore_error(
        &mut self,
        _: &IgnoreError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_error_menu(cx);
        self.start_ignore(window, cx);
    }

    pub(super) fn cancel_convert(
        &mut self,
        _: &CancelConvert,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(conversion) = &self.conversion {
            conversion.cancel.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    fn conversion_origin(&self, cx: &App) -> Option<(WorkbookId, SheetId, Range)> {
        let document = self.documents.sheet_on_screen()?;
        Some((
            document.id,
            document.sheet,
            self.grid.read(cx).selection().range(),
        ))
    }

    pub(super) fn start_conversion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.user_is_editing(cx) {
            return;
        }
        let Some((document, sheet, range)) = self.conversion_origin(cx) else {
            return;
        };
        let read_only = self
            .documents
            .active()
            .is_some_and(|document| document.read_only);
        if read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if self.conversion.is_some() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        if range.cell_count() > BACKGROUND_CELLS {
            self.start_background_conversion(document, sheet, range, window, cx);
        } else {
            self.queue_conversion(document, sheet, range, window, cx);
        }
    }

    fn queue_conversion(
        &mut self,
        document: WorkbookId,
        sheet: SheetId,
        range: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.documents.get(document) else {
            return;
        };
        let mark = active.edit_mark();
        let slot = ConversionSlot::new();
        let queued = self.edit_document(document, window, cx, move |wb| {
            let outcome = wb.convert_number_text(sheet, range);
            match outcome {
                Ok(outcome) => {
                    slot.fill(ConversionOutcome::Converted(outcome));
                    Ok(())
                }
                Err(error) => {
                    slot.fill(ConversionOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            return;
        }
        self.conversion = Some(Conversion {
            document,
            sheet,
            slot,
            mark,
            cancel: Arc::new(AtomicBool::new(false)),
            request: self.conversion_requests,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
    }

    fn start_background_conversion(
        &mut self,
        document: WorkbookId,
        sheet: SheetId,
        range: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.documents.get(document) else {
            return;
        };
        if active.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let Some(shared) = active.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.conversion_requests += 1;
        let request = self.conversion_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        self.conversion = Some(Conversion {
            document,
            sheet,
            slot: ConversionSlot::new(),
            mark: active.edit_mark(),
            cancel: Arc::clone(&cancel),
            request,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
        let label = t!("busy.searching").to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let update = this.update(cx, |this: &mut Workspace, cx| {
                if this
                    .conversion
                    .as_ref()
                    .is_some_and(|conversion| conversion.request == request)
                {
                    this.busy = Some(label.into());
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the searching pill");
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    workbook.scan_number_text(sheet, range, &cancel)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_scanning(request, scanned, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while numbers were scanned");
            }
        })
        .detach();
    }

    fn finish_scanning(
        &mut self,
        request: u64,
        scanned: Result<NumberTextScan, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(t!("busy.searching"), cx);
        let fresh = self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.request == request);
        if !fresh {
            return;
        }
        let cancelled = self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.cancel.load(Ordering::Relaxed));
        if cancelled {
            self.abandon_scanning(cx);
            self.notify(Severity::Info, t!("error_checking.cancelled"), cx);
            return;
        }
        let scan = match scanned {
            Ok(scan) => scan,
            Err(EngineError::Cancelled) => {
                self.abandon_scanning(cx);
                self.notify(Severity::Info, t!("error_checking.cancelled"), cx);
                return;
            }
            Err(error) => {
                self.abandon_scanning(cx);
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
        };
        if scan.cells.is_empty()
            && scan.kept_zeros == 0
            && scan.kept_long == 0
            && scan.ambiguous == 0
            && scan.merged == 0
        {
            self.abandon_scanning(cx);
            let (severity, text) = conversion_report(&NumberTextOutcome::default());
            self.notify(severity, text, cx);
            return;
        }
        let Some(conversion) = self.conversion.as_ref() else {
            return;
        };
        let (document, sheet, slot) = (conversion.document, conversion.sheet, conversion.slot.clone());
        self.busy = Some(t!("busy.converting_numbers").into());
        cx.notify();
        let queued = self.edit_document(document, window, cx, move |wb| {
            match wb.apply_number_text(sheet, &scan) {
                Ok(outcome) => {
                    slot.fill(ConversionOutcome::Converted(outcome));
                    Ok(())
                }
                Err(error) => {
                    slot.fill(ConversionOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            self.abandon_scanning(cx);
        }
    }

    fn abandon_scanning(&mut self, cx: &mut Context<Self>) {
        self.conversion = None;
        self.clear_busy(t!("busy.searching"), cx);
        self.clear_busy(t!("busy.converting_numbers"), cx);
        self.end_long_job(LongJob::ConvertingNumbers, cx);
    }

    pub(super) fn start_ignore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.user_is_editing(cx) {
            return;
        }
        let Some((document, sheet, range)) = self.conversion_origin(cx) else {
            return;
        };
        let Some(active) = self.documents.get(document) else {
            return;
        };
        if active.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if self.conversion.is_some() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let persistent = active.csv.is_none();
        let mark = active.edit_mark();
        let slot = ConversionSlot::new();
        let queued = if persistent {
            self.edit_document(document, window, cx, move |wb| {
                let outcome = wb
                    .flagged_number_text(sheet, range)
                    .and_then(|cells| wb.ignore_number_text(sheet, &cells, true))
                    .map(ConversionOutcome::Ignored);
                match outcome {
                    Ok(outcome) => {
                        slot.fill(outcome);
                        Ok(())
                    }
                    Err(error) => {
                        slot.fill(ConversionOutcome::Failed);
                        Err(error)
                    }
                }
            })
        } else {
            let Some(active) = self.documents.get_mut(document) else {
                return;
            };
            if active
                .queue_transient(move |wb| {
                    let outcome = wb
                        .flagged_number_text(sheet, range)
                        .and_then(|cells| wb.ignore_number_text(sheet, &cells, false))
                        .map(ConversionOutcome::Ignored);
                    match outcome {
                        Ok(outcome) => {
                            slot.fill(outcome);
                            Ok(())
                        }
                        Err(error) => {
                            slot.fill(ConversionOutcome::Failed);
                            Err(error)
                        }
                    }
                })
                .is_err()
            {
                self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
                return;
            }
            self.flush_edits(document, cx);
            true
        };
        if !queued {
            return;
        }
        self.conversion = Some(Conversion {
            document,
            sheet,
            slot,
            mark,
            cancel: Arc::new(AtomicBool::new(false)),
            request: self.conversion_requests,
        });
        self.start_long_job(LongJob::ConvertingNumbers, cx);
    }

    // Called when a batch of `id` ends: the conversion reports once its own batch has.
    pub(super) fn finish_conversion(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(conversion) = self.conversion.as_ref().filter(|c| c.document == id) else {
            return;
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        let settled = settle(conversion.slot.read(), queued);
        if settled == Settled::Pending {
            return;
        }
        let Some(conversion) = self.conversion.take() else {
            return;
        };
        self.clear_busy(t!("busy.converting_numbers"), cx);
        self.end_long_job(LongJob::ConvertingNumbers, cx);
        if settled.wrote_nothing()
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(conversion.mark)
        {
            self.retitle = true;
        }
        match settled {
            Settled::Converted(outcome) => {
                let (severity, text) = conversion_report(&outcome);
                self.notify(severity, text, cx);
            }
            Settled::Ignored(0) => {
                self.notify(Severity::Info, t!("error_checking.none_found"), cx);
            }
            Settled::Ignored(count) => {
                self.notify(Severity::Info, ignore_report(count), cx);
            }
            Settled::Pending | Settled::Silent => {}
        }
    }

    // The document the conversion ran in is gone, or a newer one took its place.
    pub(super) fn abandon_conversion(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .conversion
            .as_ref()
            .is_some_and(|conversion| conversion.document == id)
        {
            self.conversion = None;
            self.clear_busy(t!("busy.searching"), cx);
            self.clear_busy(t!("busy.converting_numbers"), cx);
            self.end_long_job(LongJob::ConvertingNumbers, cx);
        }
    }

    pub(super) fn finish_undo_transient(&mut self, id: WorkbookId, _cx: &mut Context<Self>) {
        let Some((document, mark, slot)) = self.undo_transient.take() else {
            return;
        };
        if document != id {
            return;
        }
        if slot.take()
            && let Some(document) = self.documents.get_mut(id)
            && document.forget_unchanged_edit(mark)
        {
            self.retitle = true;
        }
    }

    fn error_tag_rect(&self, cx: &App) -> Option<(Point<Pixels>, bool)> {
        if self.user_is_editing(cx) {
            return None;
        }
        let cell = self.error_tag_cell(cx)?;
        let grid = self.grid.read(cx);
        let corner = grid.cell_corner(cell)?;
        let zoom = grid.zoom();
        let height = grid.layout().row_height(cell.row) * zoom;
        let width = grid.layout().col_width(cell.col) * zoom;
        let inside = f32::from(corner.x) < TAG_SIZE + 4.0;
        let left = match inside {
            true => corner.x + px(width) - px(TAG_SIZE),
            false => corner.x - px(TAG_SIZE),
        };
        let top = corner.y - px(height / 2.0) - px(TAG_SIZE / 2.0);
        Some((point(left, top), inside))
    }

    pub(super) fn render_error_tag(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (at, _) = self.error_tag_rect(cx)?;
        let high_contrast = cx.try_global::<HighContrast>().is_some_and(|high| high.0);
        let (face, ink, line) = match high_contrast {
            true => (rgb(0x00_00_00), rgb(0xFF_FF_00), rgb(0xFF_FF_00)),
            false => (rgb(0xFF_C0_00), rgb(0x11_11_11), rgb(0x8A_6D_00)),
        };
        let tip = t!("error_checking.tooltip").to_string();
        let description = t!(
            "error_checking.cell_description",
            flag = t!("error_checking.number_as_text")
        );
        Some(
            div()
                .id("error-tag")
                .role(Role::Button)
                .aria_label(description)
                .absolute()
                .left(at.x)
                .top(at.y)
                .w(px(TAG_SIZE))
                .h(px(TAG_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .bg(Hsla::from(face))
                .text_color(Hsla::from(ink))
                .border_1()
                .border_color(Hsla::from(line))
                .cursor_pointer()
                .child("!")
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_error_tag_menu(window, cx)
                })),
        )
    }

    fn open_error_tag_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.error_menu.is_some() {
            self.close_error_options(&CloseErrorOptions, window, cx);
            return;
        }
        self.open_error_options(&OpenErrorOptions, window, cx);
    }

    pub(super) fn render_error_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (at, _) = self.error_tag_rect(cx)?;
        self.error_menu?;
        let left = at.x;
        let top = at.y + px(TAG_SIZE + 4.0);
        let selection = self.grid.read(cx).selection().range();
        let label = t!(
            "error_checking.menu_label",
            cell = selection,
            flag = t!("error_checking.number_as_text")
        );
        let theme = cx.theme();
        Some(
            v_flex()
                .id("error-menu")
                .role(Role::Dialog)
                .aria_label(label)
                .key_context("ErrorMenu")
                .track_focus(&self.error_focus)
                .absolute()
                .left(left)
                .top(top)
                .w(px(236.0))
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .shadow_md()
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .text_color(theme.muted_foreground)
                        .child(t!("error_checking.number_as_text")),
                )
                .child(div().h(px(1.0)).mx_2().bg(theme.border))
                .child(
                    Button::new("error-convert")
                        .label(t!("menu.convert_to_number"))
                        .tooltip(keymap::labeled(
                            cx,
                            t!("menu.convert_to_number"),
                            &ConvertToNumber,
                        ))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ConvertToNumber), cx)
                        }),
                )
                .child(
                    Button::new("error-ignore")
                        .label(t!("menu.ignore_error"))
                        .tooltip(keymap::labeled(
                            cx,
                            t!("menu.ignore_error"),
                            &IgnoreError,
                        ))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(IgnoreError), cx)
                        }),
                ),
        )
    }

    pub(super) fn with_error_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(cx.listener(|this, _: &OpenErrorOptions, window, cx| {
            this.open_error_options(&OpenErrorOptions, window, cx)
        }))
        .on_action(cx.listener(|this, _: &CloseErrorOptions, window, cx| {
            this.close_error_options(&CloseErrorOptions, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ConvertToNumber, window, cx| {
            this.convert_to_number(&ConvertToNumber, window, cx)
        }))
        .on_action(cx.listener(|this, _: &IgnoreError, window, cx| {
            this.ignore_error(&IgnoreError, window, cx)
        }))
        .on_action(cx.listener(|this, _: &CancelConvert, window, cx| {
            this.cancel_convert(&CancelConvert, window, cx)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Settled, conversion_report, ignore_report, settle};
    use crate::view::notices::Severity;
    use zenkai_engine::NumberTextOutcome;

    fn outcome(converted: u64, zeros: u64, long: u64, ambiguous: u64, merged: u64) -> NumberTextOutcome {
        NumberTextOutcome {
            converted,
            kept_zeros: zeros,
            kept_long: long,
            ambiguous,
            merged,
            hidden: false,
        }
    }

    #[test]
    fn an_empty_selection_reports_that_nothing_was_found() {
        let (severity, text) = conversion_report(&outcome(0, 0, 0, 0, 0));
        assert_eq!(severity, Severity::Info);
        assert_eq!(text, "No numbers stored as text found.");
    }

    #[test]
    fn a_clean_conversion_reports_the_count_and_undo() {
        let (severity, text) = conversion_report(&outcome(5, 0, 0, 0, 0));
        assert_eq!(severity, Severity::Info);
        assert_eq!(text, "5 cells converted to numbers. Ctrl+Z to undo");
    }

    #[test]
    fn kept_cells_are_listed_with_their_reasons() {
        let (severity, text) = conversion_report(&outcome(4, 2, 1, 0, 0));
        assert_eq!(severity, Severity::Warning);
        assert_eq!(
            text,
            "4 cells converted to numbers. Ctrl+Z to undo. \
             Kept as text so no digits are lost: 2 with leading zeros, 1 with more than 15 digits."
        );
    }

    #[test]
    fn a_conversion_that_kept_everything_hints_at_ignore() {
        let (severity, text) = conversion_report(&outcome(0, 0, 1, 0, 0));
        assert_eq!(severity, Severity::Warning);
        assert_eq!(
            text,
            "Nothing was converted. Kept as text so no digits are lost: 1 with more than 15 digits. \
             Use Ignore error to hide their flags."
        );
    }

    #[test]
    fn merged_cells_are_counted_apart_from_the_kept_list() {
        let (severity, text) = conversion_report(&outcome(1, 0, 0, 0, 2));
        assert_eq!(severity, Severity::Warning);
        assert_eq!(
            text,
            "1 cell converted to a number. Ctrl+Z to undo. Skipped 2 merged cells."
        );
    }

    #[test]
    fn ignored_cells_report_their_count_and_undo() {
        assert_eq!(
            ignore_report(1),
            "Ignored the error in 1 cell. Ctrl+Z to undo"
        );
        assert_eq!(
            ignore_report(5),
            "Ignored the errors in 5 cells. Ctrl+Z to undo"
        );
    }

    #[test]
    fn a_waiting_slot_settles_only_while_edits_are_queued() {
        use super::ConversionOutcome;
        assert_eq!(
            settle(ConversionOutcome::Waiting, true),
            Settled::Pending
        );
        assert_eq!(
            settle(ConversionOutcome::Waiting, false),
            Settled::Silent
        );
        assert_eq!(
            settle(ConversionOutcome::Failed, true),
            Settled::Silent
        );
    }
}
