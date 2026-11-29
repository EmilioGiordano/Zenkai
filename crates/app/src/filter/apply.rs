use std::sync::atomic::{AtomicU8, Ordering};

// How a background apply of a filter ended, as the UI thread reads it afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Ended {
    Pending = 0,
    Applied = 1,
    // Canceled before it started: nothing was written.
    Skipped = 2,
    // Canceled while it ran: written, then taken back.
    Undone = 3,
    Failed = 4,
}

impl Ended {
    // Total: a byte that is no outcome reads as a failure, never as a success.
    fn from_byte(byte: u8) -> Ended {
        match byte {
            0 => Ended::Pending,
            1 => Ended::Applied,
            2 => Ended::Skipped,
            3 => Ended::Undone,
            _ => Ended::Failed,
        }
    }
}

// The one place the outcome crosses from the worker to the UI thread.
#[derive(Debug, Default)]
pub struct JobOutcome(AtomicU8);

impl JobOutcome {
    pub fn set(&self, ended: Ended) {
        self.0.store(ended as u8, Ordering::SeqCst);
    }

    pub fn get(&self) -> Ended {
        Ended::from_byte(self.0.load(Ordering::SeqCst))
    }
}

#[cfg(test)]
mod tests {
    use super::{Ended, JobOutcome};

    #[test]
    fn a_new_outcome_is_pending_and_each_one_reads_back() {
        let outcome = JobOutcome::default();
        assert_eq!(outcome.get(), Ended::Pending);
        for ended in [
            Ended::Applied,
            Ended::Skipped,
            Ended::Undone,
            Ended::Failed,
            Ended::Pending,
        ] {
            outcome.set(ended);
            assert_eq!(outcome.get(), ended);
        }
    }

    #[test]
    fn a_byte_that_is_no_outcome_reads_as_a_failure() {
        assert_eq!(Ended::from_byte(200), Ended::Failed);
    }
}
