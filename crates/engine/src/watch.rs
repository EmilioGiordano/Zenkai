use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::error::EngineError;

// Cells worked between two looks at the cancel flag: a few milliseconds of work.
const CHECK_EVERY: u64 = 4096;

// The cancel flag and progress count of a long fill, which the app reads while it runs.
// Work is only ever cancelled before anything is written.
pub(crate) struct Watch<'a> {
    cancel: &'a AtomicBool,
    progress: Option<&'a AtomicU64>,
    pending: u64,
}

impl<'a> Watch<'a> {
    pub(crate) fn new(cancel: &'a AtomicBool, progress: &'a AtomicU64) -> Watch<'a> {
        Watch {
            cancel,
            progress: Some(progress),
            pending: 0,
        }
    }

    // Planning can be cancelled but is not the progress the app shows.
    pub(crate) fn cancel_only(cancel: &'a AtomicBool) -> Watch<'a> {
        Watch {
            cancel,
            progress: None,
            pending: 0,
        }
    }

    pub(crate) fn tick(&mut self, cells: u64) -> Result<(), EngineError> {
        self.pending += cells;
        if self.pending >= CHECK_EVERY {
            self.flush()?;
        }
        Ok(())
    }

    pub(crate) fn flush(&mut self) -> Result<(), EngineError> {
        if let Some(progress) = self.progress {
            progress.fetch_add(self.pending, Ordering::Relaxed);
        }
        self.pending = 0;
        if self.cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_counts_every_cell_once_flushed() {
        let (cancel, progress) = (AtomicBool::new(false), AtomicU64::new(0));
        let mut watch = Watch::new(&cancel, &progress);
        for _ in 0..5000 {
            watch.tick(1).unwrap();
        }
        assert_eq!(progress.load(Ordering::Relaxed), 4096);
        watch.flush().unwrap();
        assert_eq!(progress.load(Ordering::Relaxed), 5000);
    }

    #[test]
    fn a_cancel_is_seen_at_the_next_check() {
        let cancel = AtomicBool::new(false);
        let mut watch = Watch::cancel_only(&cancel);
        watch.tick(10).unwrap();
        cancel.store(true, Ordering::Relaxed);
        assert!(watch.tick(10).is_ok());
        assert!(matches!(
            watch.tick(CHECK_EVERY),
            Err(EngineError::Cancelled)
        ));
        assert!(matches!(watch.flush(), Err(EngineError::Cancelled)));
    }
}
