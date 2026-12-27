use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;
use zenkai_engine::{ClearedRules, EngineError, RuleAdded, Workbook};
use zenkai_i18n::t;
use zenkai_types::{SheetId, WorkbookId};

use super::condfmt::CondFmt;
use super::{Severity, Workspace};
use crate::document::{Document, EditMark};
use crate::job_pill::LongJob;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Add,
    Clear,
}

impl Command {
    fn long_job(self) -> LongJob {
        match self {
            Command::Add => LongJob::CondFmt,
            Command::Clear => LongJob::ClearingRules,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Written {
    Rule(RuleAdded),
    Cleared(ClearedRules),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Waiting,
    Written(Written),
    Cancelled,
    Failed,
}

#[derive(Clone)]
pub(super) struct Slot(Arc<Mutex<Outcome>>);

impl Slot {
    pub(super) fn new() -> Slot {
        Slot(Arc::new(Mutex::new(Outcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: Outcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> Outcome {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

pub(super) struct Working {
    command: Command,
    pub(super) document: WorkbookId,
    slot: Slot,
    mark: EditMark,
    pub(super) cancel: Arc<AtomicBool>,
}

// The steps of a background rule edit: nothing is written once it is cancelled, and a cancel
// that arrives while it writes, or a write that fails partway, takes the step back. The write
// gets `cancelled` too, so its loops over the sheet's rules stop at a cancel.
pub(super) fn apply(
    workbook: &mut Workbook,
    cancelled: impl Fn() -> bool,
    write: impl FnOnce(&mut Workbook, &dyn Fn() -> bool) -> Result<Written, EngineError>,
) -> (Outcome, Result<(), EngineError>) {
    if cancelled() {
        return (Outcome::Cancelled, Ok(()));
    }
    let depth = workbook.undo_depth();
    let written = write(workbook, &cancelled);
    let stopped = matches!(written, Err(EngineError::Cancelled)) || cancelled();
    let undone = if stopped || written.is_err() {
        workbook.take_back_past(depth)
    } else {
        Ok(())
    };
    match (written, undone) {
        (Ok(_) | Err(EngineError::Cancelled), Ok(())) if stopped => (Outcome::Cancelled, Ok(())),
        (Ok(written), Ok(())) => (Outcome::Written(written), Ok(())),
        (Err(error), Ok(())) | (_, Err(error)) => (Outcome::Failed, Err(error)),
    }
}

// What a command queues on the document: it runs on the worker and leaves its outcome in the
// slot for `finish_condfmt`.
pub(super) fn edit(
    slot: Slot,
    stop: Arc<AtomicBool>,
    write: impl FnOnce(&mut Workbook, &dyn Fn() -> bool) -> Result<Written, EngineError>
    + Send
    + 'static,
) -> impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send + 'static {
    move |workbook| {
        let (outcome, result) = apply(workbook, || stop.load(Ordering::Relaxed), write);
        slot.fill(outcome);
        result
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Settled {
    Written(Written),
    NothingWritten(Option<&'static str>),
}

// A failed command shows the engine's error through the edit batch, so it adds no notice here.
// An edit that never ran (`Waiting` with nothing queued) wrote nothing either.
fn settle(outcome: Outcome) -> Settled {
    match outcome {
        Outcome::Waiting => Settled::NothingWritten(None),
        Outcome::Written(Written::Rule(RuleAdded::AlreadyThere)) => {
            Settled::NothingWritten(Some(t!("condfmt.already_there")))
        }
        Outcome::Written(written) => Settled::Written(written),
        Outcome::Cancelled => Settled::NothingWritten(Some(t!("condfmt.cancelled"))),
        Outcome::Failed => Settled::NothingWritten(None),
    }
}

impl Workspace {
    // Queues what `write_on` makes for `sheet` on the active document and shows the busy pill
    // until it ends. False when
    // it was not queued, with the user told why.
    pub(super) fn start_condfmt_job<W>(
        &mut self,
        command: Command,
        sheet: SheetId,
        write_on: impl FnOnce(SheetId) -> W + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool
    where
        W: FnOnce(&mut Workbook, &dyn Fn() -> bool) -> Result<Written, EngineError>
            + Send
            + 'static,
    {
        let Some(document) = self.documents.active() else {
            return false;
        };
        let (document_id, mark) = (document.id, document.edit_mark());
        let slot = Slot::new();
        let cancel = Arc::new(AtomicBool::new(false));
        let (left, stop) = (slot.clone(), Arc::clone(&cancel));
        let queued = self.edit_on(sheet, window, cx, move |workbook, sheet| {
            edit(left, stop, write_on(sheet))(workbook)
        });
        if !queued {
            self.refuse_unqueued_condfmt(cx);
            return false;
        }
        self.condfmt = CondFmt::Working(Box::new(Working {
            command,
            document: document_id,
            slot,
            mark,
            cancel,
        }));
        self.start_long_job(command.long_job(), cx);
        self.focus_grid(window, cx);
        true
    }

    pub(super) fn finish_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let outcome = match &self.condfmt {
            CondFmt::Working(working) if working.document == id => working.slot.read(),
            _ => return,
        };
        let queued = self.documents.get(id).is_some_and(Document::has_pending);
        if outcome == Outcome::Waiting && queued {
            return;
        }
        let CondFmt::Working(working) = std::mem::take(&mut self.condfmt) else {
            return;
        };
        self.end_long_job(working.command.long_job(), cx);
        match settle(outcome) {
            Settled::Written(Written::Rule(_)) => {}
            Settled::Written(Written::Cleared(cleared)) => {
                let removed = t!("condfmt.clear_removed", count = cleared.removed);
                let trimmed = t!("condfmt.clear_trimmed", count = cleared.trimmed);
                self.notify(
                    Severity::Info,
                    t!("condfmt.cleared", removed = removed, trimmed = trimmed),
                    cx,
                );
            }
            Settled::NothingWritten(notice) => {
                self.forget_unchanged_condfmt(id, working.mark);
                if let Some(notice) = notice {
                    self.notify(Severity::Info, notice, cx);
                }
            }
        }
    }

    pub(super) fn abandon_condfmt(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        match &self.condfmt {
            CondFmt::Working(working) if working.document == id => {
                let job = working.command.long_job();
                self.condfmt = CondFmt::Idle;
                self.end_long_job(job, cx);
            }
            // The read ends its own pill when it returns.
            CondFmt::Reading(reading) if reading.origin.document == id => {
                reading.cancel.store(true, Ordering::Relaxed);
                self.condfmt = CondFmt::Idle;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use zenkai_engine::{ClearedRules, Engine, EngineError, RuleAdded, Workbook};
    use zenkai_types::{CellPos, SheetId};

    use super::{Outcome, Settled, Written, apply, settle};
    use crate::whole_history;

    fn written(rule: RuleAdded) -> Result<Written, EngineError> {
        Ok(Written::Rule(rule))
    }

    #[test]
    fn a_write_that_ends_uncancelled_reports_what_it_wrote() {
        let mut book = Workbook::new_empty().unwrap();
        let (outcome, result) = apply(&mut book, || false, |_, _| written(RuleAdded::Added));
        assert_eq!(outcome, Outcome::Written(Written::Rule(RuleAdded::Added)));
        assert!(result.is_ok());
    }

    #[test]
    fn a_cancel_before_the_write_skips_it() {
        let mut book = Workbook::new_empty().unwrap();
        let ran = Cell::new(false);
        let (outcome, result) = apply(
            &mut book,
            || true,
            |_, _| {
                ran.set(true);
                written(RuleAdded::Added)
            },
        );
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(result.is_ok() && !ran.get());
    }

    #[test]
    fn a_cancel_that_arrives_during_the_write_reports_cancelled() {
        let mut book = Workbook::new_empty().unwrap();
        let calls = Cell::new(0);
        let (outcome, result) = apply(
            &mut book,
            || {
                calls.set(calls.get() + 1);
                calls.get() > 1
            },
            |_, _| written(RuleAdded::Added),
        );
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(result.is_ok());
    }

    #[test]
    fn a_rule_edit_cancelled_or_failed_part_way_keeps_every_older_step() {
        for cancelled in [true, false] {
            let mut book = Workbook::new_empty().unwrap();
            whole_history::fill(&mut book);
            let calls = Cell::new(0);
            let (outcome, _) = apply(
                &mut book,
                || {
                    calls.set(calls.get() + 1);
                    cancelled && calls.get() > 1
                },
                |book, _| {
                    book.set_input(SheetId(0), CellPos::default(), "part")?;
                    match cancelled {
                        true => written(RuleAdded::Added),
                        false => Err(EngineError::UnknownSheet(SheetId(9))),
                    }
                },
            );
            let expected = match cancelled {
                true => Outcome::Cancelled,
                false => Outcome::Failed,
            };
            assert_eq!(outcome, expected);
            whole_history::assert_whole(&mut book);
        }
    }

    #[test]
    fn a_write_that_stops_at_the_cancel_it_was_given_reports_cancelled() {
        let mut book = Workbook::new_empty().unwrap();
        let calls = Cell::new(0);
        let (outcome, result) = apply(
            &mut book,
            || {
                calls.set(calls.get() + 1);
                calls.get() > 1
            },
            |_, cancelled| {
                assert!(cancelled());
                Err(EngineError::Cancelled)
            },
        );
        assert_eq!(outcome, Outcome::Cancelled);
        assert!(result.is_ok());
    }

    #[test]
    fn a_failed_write_fails_the_edit_with_the_engines_error() {
        let mut book = Workbook::new_empty().unwrap();
        let (outcome, result) = apply(
            &mut book,
            || false,
            |_, _| Err(EngineError::UnknownSheet(zenkai_types::SheetId(9))),
        );
        assert_eq!(outcome, Outcome::Failed);
        assert!(matches!(result, Err(EngineError::UnknownSheet(_))));
    }

    #[test]
    fn what_each_outcome_tells_the_user_and_whether_the_document_is_put_back() {
        let cleared = ClearedRules {
            removed: 2,
            trimmed: 1,
            others: Vec::new(),
        };
        assert_eq!(settle(Outcome::Waiting), Settled::NothingWritten(None));
        assert_eq!(
            settle(Outcome::Written(Written::Rule(RuleAdded::Added))),
            Settled::Written(Written::Rule(RuleAdded::Added))
        );
        assert_eq!(
            settle(Outcome::Written(Written::Rule(RuleAdded::AlreadyThere))),
            Settled::NothingWritten(Some(
                "An identical rule is already on the sheet, so nothing was added."
            ))
        );
        assert_eq!(
            settle(Outcome::Written(Written::Cleared(cleared.clone()))),
            Settled::Written(Written::Cleared(cleared))
        );
        assert_eq!(
            settle(Outcome::Cancelled),
            Settled::NothingWritten(Some("Cancelled. Nothing was changed."))
        );
        assert_eq!(settle(Outcome::Failed), Settled::NothingWritten(None));
    }
}
