use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_channel::{Receiver, Sender};

// The background jobs that make the totals: the last one asked for, and those cancelled that
// have not let go of the workbook yet.
#[derive(Default)]
pub struct StatsJobs {
    cancel: Arc<AtomicBool>,
    reading: Vec<Receiver<()>>,
    commands_waiting: usize,
}

// Dropped by its job once it no longer reads the workbook.
pub struct Reading {
    pub cancel: Arc<AtomicBool>,
    _done: Sender<()>,
}

pub struct Readers(Vec<Receiver<()>>);

impl StatsJobs {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    // The job before is cancelled. `None` while a command waits for the workbook.
    pub fn start(&mut self) -> Option<Reading> {
        self.cancel();
        self.reading.retain(|job| !job.is_closed());
        if self.commands_waiting > 0 {
            return None;
        }
        self.cancel = Arc::default();
        let (done, job) = async_channel::bounded(1);
        self.reading.push(job);
        Some(Reading {
            cancel: Arc::clone(&self.cancel),
            _done: done,
        })
    }

    // For a command that writes to the workbook on the UI thread, which cannot wait there. With
    // `Some` it runs once they have left and then calls `release`; no job starts until then.
    pub fn hold(&mut self) -> Option<Readers> {
        self.reading.retain(|job| !job.is_closed());
        if self.reading.is_empty() {
            return None;
        }
        self.cancel();
        self.commands_waiting += 1;
        Some(Readers(self.reading.clone()))
    }

    // Whether the totals can be made again.
    pub fn release(&mut self) -> bool {
        self.commands_waiting -= 1;
        self.commands_waiting == 0
    }
}

impl Readers {
    // Nothing is ever sent: the channel ends when its job drops the other side.
    pub async fn left(self) {
        for job in self.0 {
            while job.recv().await.is_ok() {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_job_starts_at_once_and_cancels_the_one_before() {
        let mut jobs = StatsJobs::default();
        let first = jobs.start().unwrap();
        let second = jobs.start().unwrap();
        assert!(first.cancel.load(Ordering::Relaxed));
        assert!(!second.cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn a_command_waits_for_every_job_that_still_reads() {
        let mut jobs = StatsJobs::default();
        assert!(jobs.hold().is_none(), "nothing reads the workbook");
        let (first, second) = (jobs.start().unwrap(), jobs.start().unwrap());
        let readers = jobs.hold().unwrap();
        assert!(second.cancel.load(Ordering::Relaxed));
        assert!(jobs.start().is_none(), "the command goes first");
        assert!(readers.0.iter().all(|job| !job.is_closed()));
        drop((first, second));
        assert!(readers.0.iter().all(Receiver::is_closed));
        assert!(jobs.hold().is_none(), "the command can run");
        assert!(jobs.release());
        assert!(jobs.start().is_some());
    }
}
