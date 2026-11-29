use std::sync::{Arc, Mutex, PoisonError};

use zenkai_engine::{EngineError, RemovedRows};

use super::report::Report;
use super::target::Refusal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Waiting,
    Done(RemovedRows),
    // The engine refused with something this command words itself.
    Refused(Refusal),
    // The engine refused; the edit failure path has already said why.
    Failed,
}

pub(crate) fn engine_refusal(error: &EngineError) -> Option<Refusal> {
    match error {
        EngineError::MergedCells(range) => Some(Refusal::Merged(*range)),
        EngineError::ArrayInRange(range) => Some(Refusal::Array(*range)),
        EngineError::DuplicateKeysTooLarge => Some(Refusal::TooManyCells),
        _ => None,
    }
}

#[derive(Clone)]
pub(crate) struct Slot(Arc<Mutex<Outcome>>);

impl Slot {
    pub(crate) fn new() -> Slot {
        Slot(Arc::new(Mutex::new(Outcome::Waiting)))
    }

    pub(crate) fn fill(&self, outcome: Outcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(crate) fn read(&self) -> Outcome {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    Pending,
    Silent,
    Reported(Report),
    Refused(Refusal),
}

impl Settled {
    // Nothing was written, so the document is as it was before the edit was queued.
    pub(crate) fn wrote_nothing(&self) -> bool {
        match self {
            Settled::Silent | Settled::Refused(_) | Settled::Reported(Report::NoneFound) => true,
            Settled::Pending | Settled::Reported(Report::Removed { .. }) => false,
        }
    }
}

pub(crate) fn settle(outcome: Outcome, edits_still_queued: bool) -> Settled {
    match outcome {
        Outcome::Done(rows) => Settled::Reported(Report::of(rows)),
        Outcome::Refused(refusal) => Settled::Refused(refusal),
        Outcome::Waiting if edits_still_queued => Settled::Pending,
        Outcome::Waiting | Outcome::Failed => Settled::Silent,
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{EngineError, RemovedRows};
    use zenkai_types::Range;

    use super::{Outcome, Settled, Slot, engine_refusal, settle};
    use crate::dedupe::report::Report;
    use crate::dedupe::target::Refusal;

    fn rows(removed: u32) -> RemovedRows {
        RemovedRows {
            removed,
            remaining: 4,
            hidden_removed: 0,
        }
    }

    #[test]
    fn the_slot_starts_waiting_and_keeps_what_the_edit_leaves() {
        let slot = Slot::new();
        assert_eq!(slot.read(), Outcome::Waiting);
        let edit_side = slot.clone();
        edit_side.fill(Outcome::Done(rows(2)));
        assert_eq!(slot.read(), Outcome::Done(rows(2)));
    }

    #[test]
    fn a_finished_removal_reports_even_when_more_edits_are_queued() {
        assert_eq!(
            settle(Outcome::Done(rows(2)), true),
            Settled::Reported(Report::of(rows(2)))
        );
        assert_eq!(
            settle(Outcome::Done(rows(0)), false),
            Settled::Reported(Report::NoneFound)
        );
    }

    #[test]
    fn a_removal_that_has_not_run_waits_while_edits_are_queued_and_gives_up_after() {
        assert_eq!(settle(Outcome::Waiting, true), Settled::Pending);
        assert_eq!(settle(Outcome::Waiting, false), Settled::Silent);
    }

    #[test]
    fn a_refused_removal_says_nothing_of_its_own() {
        assert_eq!(settle(Outcome::Failed, false), Settled::Silent);
        assert_eq!(settle(Outcome::Failed, true), Settled::Silent);
    }

    #[test]
    fn every_outcome_that_wrote_nothing_gives_the_document_back_its_mark() {
        let range = Range::parse_a1("B2:B3").unwrap();
        for outcome in [
            Outcome::Done(rows(0)),
            Outcome::Failed,
            Outcome::Refused(Refusal::Array(range)),
            Outcome::Waiting,
        ] {
            assert!(settle(outcome, false).wrote_nothing(), "{outcome:?}");
        }
        assert!(!settle(Outcome::Done(rows(2)), false).wrote_nothing());
        assert!(!settle(Outcome::Waiting, true).wrote_nothing());
    }

    #[test]
    fn a_refusal_the_command_words_itself_is_reported_with_its_range() {
        let range = Range::parse_a1("B2:B3").unwrap();
        assert_eq!(
            engine_refusal(&EngineError::ArrayInRange(range)),
            Some(Refusal::Array(range))
        );
        assert_eq!(
            engine_refusal(&EngineError::MergedCells(range)),
            Some(Refusal::Merged(range))
        );
        assert_eq!(
            engine_refusal(&EngineError::DuplicateKeysTooLarge),
            Some(Refusal::TooManyCells)
        );
        assert_eq!(
            settle(Outcome::Refused(Refusal::TooLarge), false),
            Settled::Refused(Refusal::TooLarge)
        );
    }

    #[test]
    fn other_engine_errors_keep_the_edit_failure_path() {
        assert_eq!(engine_refusal(&EngineError::NoKeyColumns), None);
        assert_eq!(engine_refusal(&EngineError::Rejected("stale".into())), None);
    }
}
