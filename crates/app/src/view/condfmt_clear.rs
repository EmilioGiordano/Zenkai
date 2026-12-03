use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{ClearedRules, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId, WorkbookId};

use super::condfmt::CondFmt;
use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document::{Document, EditMark};
use crate::job_pill::LongJob;

pub(super) struct Alert {
    pub(super) origin: Origin,
    pub(super) selection: [Range; 1],
    pub(super) outlook: ClearedRules,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
}

#[derive(Clone)]
pub(super) struct ClearSlot(Arc<Mutex<ClearOutcome>>);

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum ClearOutcome {
    Waiting,
    Cleared(ClearedRules),
    Cancelled,
    Failed,
}

impl ClearSlot {
    pub(super) fn new() -> ClearSlot {
        ClearSlot(Arc::new(Mutex::new(ClearOutcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: ClearOutcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> ClearOutcome {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

pub(super) struct Clearing {
    pub(super) document: WorkbookId,
    pub(super) slot: ClearSlot,
    pub(super) mark: EditMark,
    pub(super) cancel: Arc<AtomicBool>,
}

// The steps of a background clear: nothing is written once it is cancelled, and a cancel that
// arrives while it writes, or a write that fails partway, takes the step back.
fn apply_clear(
    workbook: &mut Workbook,
    sheet: SheetId,
    selection: &[Range],
    cancelled: impl Fn() -> bool,
) -> (ClearOutcome, Result<(), EngineError>) {
    if cancelled() {
        return (ClearOutcome::Cancelled, Ok(()));
    }
    let depth = workbook.undo_depth();
    let written = workbook.clear_rules(sheet, selection);
    let stopped = cancelled();
    let undone = if stopped || written.is_err() {
        workbook.take_back_past(depth)
    } else {
        Ok(())
    };
    match (written, undone) {
        (Ok(_), Ok(())) if stopped => (ClearOutcome::Cancelled, Ok(())),
        (Ok(cleared), Ok(())) => (ClearOutcome::Cleared(cleared), Ok(())),
        (Err(error), Ok(())) | (_, Err(error)) => (ClearOutcome::Failed, Err(error)),
    }
}

// What Clear Rules queues on the document: it runs on the worker and leaves its outcome in
// the slot for `finish_clear_condfmt`.
fn clear_rules_edit(
    slot: ClearSlot,
    stop: Arc<AtomicBool>,
    sheet: SheetId,
    selection: [Range; 1],
) -> impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static {
    move |workbook| {
        let (outcome, result) =
            apply_clear(workbook, sheet, &selection, || stop.load(Ordering::Relaxed));
        slot.fill(outcome);
        result
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ClearSettled {
    Pending,
    Cleared { removed: usize, trimmed: usize },
    NothingCleared(Option<&'static str>),
}

// A failed clear shows the engine's error through the edit batch, so it adds no notice here.
fn settle_clear(outcome: ClearOutcome) -> ClearSettled {
    match outcome {
        ClearOutcome::Waiting => ClearSettled::Pending,
        ClearOutcome::Cleared(cleared) => ClearSettled::Cleared {
            removed: cleared.removed,
            trimmed: cleared.trimmed,
        },
        ClearOutcome::Cancelled => ClearSettled::NothingCleared(Some(t!("condfmt.cancelled"))),
        ClearOutcome::Failed => ClearSettled::NothingCleared(None),
    }
}

impl Workspace {
    pub(super) fn open_clear_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Dialog(_) | CondFmt::Alert(_) => return,
            CondFmt::Adding(_) | CondFmt::Clearing(_) => {
                self.notify(Severity::Info, t!("condfmt.ignored_while_busy"), cx);
                return;
            }
            CondFmt::Idle => {}
        }
        if !self.condfmt_guard(cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if document.workbook().is_none() || document.has_pending() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let selection = self.grid.read(cx).selection();
        let ranges = [selection.range()];
        let sheet = document.sheet;
        let read = document
            .workbook()
            .map(|book| book.clear_rules_outlook(sheet, &ranges));
        let outlook = match read {
            Some(Ok(outlook)) => outlook,
            Some(Err(error)) => {
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
            None => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            }
        };
        if outlook.removed == 0 && outlook.trimmed == 0 {
            self.notify(
                Severity::Info,
                t!("condfmt.nothing_to_clear", range = ranges[0].to_string()),
                cx,
            );
            return;
        }
        if outlook.others.is_empty() {
            self.start_clear_condfmt(ranges, window, cx);
            return;
        }
        let origin = Origin::of(document, selection);
        self.condfmt = CondFmt::Alert(Box::new(Alert {
            origin,
            selection: ranges,
            outlook,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
        }));
        self.focus_condfmt_first(window, cx);
    }

    fn start_clear_condfmt(
        &mut self,
        selection: [Range; 1],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        let (document_id, sheet, mark) = (document.id, document.sheet, document.edit_mark());
        let slot = ClearSlot::new();
        let left_by_edit = slot.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let queued = self.edit(
            window,
            cx,
            clear_rules_edit(left_by_edit, stop, sheet, selection),
        );
        if queued {
            self.condfmt = CondFmt::Clearing(Box::new(Clearing {
                document: document_id,
                slot,
                mark,
                cancel,
            }));
            self.start_long_job(LongJob::ClearingRules, cx);
        } else {
            self.refuse_unqueued_condfmt(cx);
        }
        self.focus_grid(window, cx);
    }

    pub(super) fn confirm_clear_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Alert(alert) = &self.condfmt else {
            return;
        };
        let (origin, selection) = (alert.origin, alert.selection);
        self.condfmt = CondFmt::Idle;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if current {
            self.start_clear_condfmt(selection, window, cx);
        } else {
            self.focus_grid(window, cx);
            self.notify(Severity::Warning, t!("condfmt.clear_stale"), cx);
        }
    }

    pub(super) fn finish_clear_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let outcome = match &self.condfmt {
            CondFmt::Clearing(clearing) if clearing.document == id => clearing.slot.read(),
            _ => return,
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        if outcome == ClearOutcome::Waiting && queued {
            return;
        }
        let CondFmt::Clearing(clearing) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        self.end_long_job(LongJob::ClearingRules, cx);
        match settle_clear(outcome) {
            ClearSettled::Pending => {}
            ClearSettled::Cleared { removed, trimmed } => {
                let removed = t!("condfmt.clear_removed", count = removed);
                let trimmed = t!("condfmt.clear_trimmed", count = trimmed);
                self.notify(
                    Severity::Info,
                    t!("condfmt.cleared", removed = removed, trimmed = trimmed),
                    cx,
                );
            }
            ClearSettled::NothingCleared(notice) => {
                self.forget_unchanged_condfmt(id, clearing.mark);
                if let Some(notice) = notice {
                    self.notify(Severity::Info, notice, cx);
                }
            }
        }
    }

    pub(super) fn abandon_clear_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if matches!(&self.condfmt, CondFmt::Clearing(clearing) if clearing.document == id) {
            self.condfmt = CondFmt::Idle;
            self.end_long_job(LongJob::ClearingRules, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{ClearedRules, Engine, HighlightRule, Preset, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{
        ClearOutcome, ClearSettled, ClearSlot, apply_clear, clear_rules_edit, settle_clear,
    };

    const SHEET: SheetId = SheetId(0);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> [Range; 1] {
        [Range::parse_a1(a1).unwrap()]
    }

    fn highlighted_column() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec!["1".to_string()], vec!["20".to_string()]];
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book.add_highlight_rule(
            SHEET,
            &range("A1:A2"),
            &HighlightRule::GreaterThan("10".to_string()),
            Preset::LightRedFill,
        )
        .unwrap();
        book
    }

    fn highlighted(book: &Workbook) -> bool {
        book.shown_style(SHEET, pos("A2")).unwrap().fill.is_some()
    }

    fn run(book: &mut Workbook, stop: &Arc<AtomicBool>, selection: &str) -> ClearOutcome {
        let slot = ClearSlot::new();
        let edit = clear_rules_edit(slot.clone(), Arc::clone(stop), SHEET, range(selection));
        edit(book).unwrap();
        slot.read()
    }

    #[test]
    fn the_queued_clear_removes_the_rules_and_one_undo_brings_them_back() {
        let mut book = highlighted_column();
        let stop = Arc::new(AtomicBool::new(false));
        let ClearOutcome::Cleared(cleared) = run(&mut book, &stop, "A1:A2") else {
            panic!("the clear did not report its outcome");
        };
        assert_eq!((cleared.removed, cleared.trimmed), (1, 0));
        assert!(!highlighted(&book));
        book.undo().unwrap();
        assert!(highlighted(&book));
    }

    #[test]
    fn a_selection_inside_a_rule_trims_it_to_the_cells_outside() {
        let mut book = highlighted_column();
        let stop = Arc::new(AtomicBool::new(false));
        let ClearOutcome::Cleared(cleared) = run(&mut book, &stop, "A1") else {
            panic!("the clear did not report its outcome");
        };
        assert_eq!((cleared.removed, cleared.trimmed), (0, 1));
        assert!(highlighted(&book));
    }

    #[test]
    fn a_cancel_before_the_queued_clear_runs_keeps_every_rule() {
        let mut book = highlighted_column();
        let stop = Arc::new(AtomicBool::new(true));
        assert_eq!(run(&mut book, &stop, "A1:A2"), ClearOutcome::Cancelled);
        assert!(highlighted(&book));
    }

    #[test]
    fn a_cancel_that_arrives_while_the_clear_writes_takes_the_removal_back() {
        let mut book = highlighted_column();
        let depth = book.undo_depth();
        let calls = Cell::new(0);
        let (outcome, result) = apply_clear(&mut book, SHEET, &range("A1:A2"), || {
            calls.set(calls.get() + 1);
            calls.get() > 1
        });
        assert_eq!(outcome, ClearOutcome::Cancelled);
        assert!(result.is_ok());
        assert!(highlighted(&book));
        assert_eq!(book.undo_depth(), depth);
    }

    #[test]
    fn a_clear_the_engine_refuses_fails_the_edit_and_changes_nothing() {
        let mut book = highlighted_column();
        let depth = book.undo_depth();
        let (outcome, result) = apply_clear(&mut book, SheetId(9), &range("A1:A2")[..], || false);
        assert_eq!(outcome, ClearOutcome::Failed);
        assert!(result.is_err());
        assert!(highlighted(&book));
        assert_eq!(book.undo_depth(), depth);
    }

    #[test]
    fn what_each_outcome_tells_the_user_and_whether_the_document_is_put_back() {
        assert_eq!(settle_clear(ClearOutcome::Waiting), ClearSettled::Pending);
        assert_eq!(
            settle_clear(ClearOutcome::Cleared(ClearedRules {
                removed: 2,
                trimmed: 1,
                others: Vec::new(),
            })),
            ClearSettled::Cleared {
                removed: 2,
                trimmed: 1
            }
        );
        assert_eq!(
            settle_clear(ClearOutcome::Cancelled),
            ClearSettled::NothingCleared(Some("Cancelled. Nothing was changed."))
        );
        assert_eq!(
            settle_clear(ClearOutcome::Failed),
            ClearSettled::NothingCleared(None)
        );
    }
}
