use std::io;
use std::time::Duration;

use memory_stats::memory_stats;

use crate::process::MEMORY_CEILING_ENVIRONMENT;

const CHECK_EVERY: Duration = Duration::from_millis(100);

// pdfium takes its memory by itself, outside any Rust allocator, so what the process holds is
// looked at from time to time. Over the ceiling this process ends alone, where memory without a
// limit would leave the whole machine swapping.
pub fn keep_under_ceiling() -> io::Result<()> {
    let ceiling = std::env::var(MEMORY_CEILING_ENVIRONMENT)
        .ok()
        .and_then(|bytes| bytes.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("started without a memory ceiling"))?;
    let held = held().ok_or_else(|| io::Error::other("its memory cannot be measured"))?;
    if held > ceiling {
        return Err(io::Error::other("it already holds more than its ceiling"));
    }
    std::thread::Builder::new()
        .name("pdf-host-memory".to_string())
        .spawn(move || {
            wait_until_over(ceiling, self::held, || std::thread::sleep(CHECK_EVERY));
            tracing::error!(ceiling, "the PDF host went over its memory ceiling");
            std::process::exit(1);
        })?;
    Ok(())
}

fn wait_until_over(ceiling: u64, held: impl Fn() -> Option<u64>, pause: impl Fn()) {
    while held().is_none_or(|held| held <= ceiling) {
        pause();
    }
}

// On Windows what is committed and not the working set, which stays low while the system pages
// the process out. Elsewhere `virtual_mem` is the address space, most of it never used.
fn held() -> Option<u64> {
    let stats = memory_stats()?;
    let bytes = if cfg!(windows) {
        stats.virtual_mem
    } else {
        stats.physical_mem
    };
    u64::try_from(bytes).ok()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn it_waits_while_the_memory_fits_or_cannot_be_measured() {
        let looks = [Some(5), None, Some(10), Some(11), Some(3)];
        let pauses = Cell::new(0);
        wait_until_over(10, || looks[pauses.get()], || pauses.set(pauses.get() + 1));
        assert_eq!(pauses.get(), 3);
    }

    #[test]
    fn what_is_held_grows_with_what_is_taken() {
        const TAKEN: usize = 256 * 1024 * 1024;
        let before = held().unwrap();
        let taken = std::hint::black_box(vec![1u8; TAKEN]);
        let after = held().unwrap();
        assert!(after >= before + TAKEN as u64 / 2, "{before} {after}");
        drop(taken);
    }
}
