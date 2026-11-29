use std::sync::{Arc, Mutex, PoisonError};

use zenkai_engine::RemovedRows;

use super::report::Report;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Waiting,
    Done(RemovedRows),
    // The engine refused; the edit failure path has already said why.
    Failed,
}

// Where the queued edit leaves what it did, for the foreground to read once the batch ends.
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
    // The edit is still queued behind another batch.
    Pending,
    // Nothing to say: it failed, or never ran.
    Silent,
    Reported(Report),
}

pub(crate) fn settle(outcome: Outcome, edits_still_queued: bool) -> Settled {
    match outcome {
        Outcome::Done(rows) => Settled::Reported(Report::of(rows)),
        Outcome::Waiting if edits_still_queued => Settled::Pending,
        Outcome::Waiting | Outcome::Failed => Settled::Silent,
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::RemovedRows;

    use super::{Outcome, Settled, Slot, settle};
    use crate::dedupe::report::Report;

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
}
