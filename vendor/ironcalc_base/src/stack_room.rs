#![forbid(unsafe_code)]

//! Room on the stack for the functions that call themselves once for each level of a formula.
//! `1+1+1...` has as many levels as terms, thousands of them in the longest formula, and the
//! thread that reads it may be the one of a window, which has 1 MB or less on some systems.

use std::{cell::Cell, hint::black_box, panic::resume_unwind, thread};

// What a thread is let use. The smallest stacks of the threads that read formulas have 512 KB.
const USED_BEFORE_MOVING: usize = 256 * 1024;

const LARGE_STACK: usize = 256 * 1024 * 1024;
// Kept free for what runs between two looks at the stack.
const LARGE_STACK_RESERVE: usize = 1024 * 1024;

#[derive(Clone, Copy)]
struct Stack {
    // The highest address seen, as a stack grows down.
    top: usize,
    limit: usize,
}

thread_local! {
    static STACK: Cell<Stack> = const {
        Cell::new(Stack {
            top: 0,
            limit: USED_BEFORE_MOVING,
        })
    };
}

#[inline(never)]
fn address_on_the_stack() -> usize {
    let marker = 0u8;
    black_box(&marker) as *const u8 as usize
}

/// Whether the thread has used most of the stack it is let use.
pub(crate) fn is_short() -> bool {
    let here = address_on_the_stack();
    // A thread that ends drops what it holds when this is gone already.
    STACK
        .try_with(|stack| {
            let Stack { top, limit } = stack.get();
            if here > top {
                stack.set(Stack { top: here, limit });
            }
            top.saturating_sub(here) > limit
        })
        .unwrap_or(false)
}

/// Called first on a thread that was started with a stack of `bytes`, which lets it use them.
/// Every thread is taken for one with a small stack until then.
pub fn tell_stack_size(bytes: usize) {
    STACK.set(Stack {
        top: address_on_the_stack(),
        limit: bytes
            .saturating_sub(LARGE_STACK_RESERVE)
            .max(USED_BEFORE_MOVING),
    });
}

/// Runs `job` on a thread with a large stack, this one if it is. For work over many formulas,
/// which would start a thread for each of the long ones otherwise.
pub fn with_large_stack<T: Send>(job: impl FnOnce() -> T + Send) -> T {
    if STACK.get().limit > USED_BEFORE_MOVING {
        job()
    } else {
        on_a_large_stack(job)
    }
}

/// Runs `job` here, or on another thread with a large stack when this one is short of it.
#[inline]
pub(crate) fn with_room<T: Send>(job: impl FnOnce() -> T + Send) -> T {
    if is_short() {
        on_a_large_stack(job)
    } else {
        job()
    }
}

fn on_a_large_stack<T: Send>(job: impl FnOnce() -> T + Send) -> T {
    let mut job = Some(job);
    let mut given = None;
    let mut run = || given = job.take().map(|job| job());
    let ended = thread::scope(|scope| {
        thread::Builder::new()
            .name("formula-levels".to_string())
            .stack_size(LARGE_STACK)
            .spawn_scoped(scope, || {
                tell_stack_size(LARGE_STACK);
                run();
            })
            .map(|thread| thread.join())
    });
    match ended {
        Ok(Ok(())) => {}
        Ok(Err(panic)) => resume_unwind(panic),
        // The system gave no thread: what is left here may still be enough.
        Err(_) => run(),
    }
    #[allow(clippy::expect_used)]
    given.expect("the job runs once")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVELS: usize = 100_000;

    fn count_levels(left: usize) -> usize {
        with_room(|| {
            if left == 0 {
                0
            } else {
                1 + count_levels(left - 1)
            }
        })
    }

    #[test]
    fn a_hundred_thousand_levels_fit_on_a_small_stack() {
        thread::scope(|scope| {
            let counted = thread::Builder::new()
                .stack_size(1024 * 1024)
                .spawn_scoped(scope, || count_levels(LEVELS));
            assert_eq!(counted.unwrap().join().unwrap(), LEVELS);
        });
    }

    #[test]
    fn a_few_levels_stay_on_their_thread() {
        let here = thread::current().id();
        assert_eq!(with_room(|| thread::current().id()), here);
    }

    // The threads the levels of some formulas run on, other than the one that asks.
    fn threads_used(formulas: usize) -> usize {
        fn deepest(left: usize) -> thread::ThreadId {
            with_room(|| {
                if left == 0 {
                    thread::current().id()
                } else {
                    black_box(deepest(left - 1))
                }
            })
        }
        let here = thread::current().id();
        let used: std::collections::HashSet<_> = (0..formulas)
            .map(|_| deepest(LEVELS))
            .filter(|used| *used != here)
            .collect();
        used.len()
    }

    #[test]
    fn work_over_many_formulas_moves_once() {
        assert_eq!(threads_used(3), 3);
        let (moved, used) = with_large_stack(|| (thread::current().id(), threads_used(3)));
        assert_ne!(moved, thread::current().id());
        assert_eq!(used, 0);
        with_large_stack(|| {
            let here = thread::current().id();
            assert_eq!(with_large_stack(|| thread::current().id()), here);
        });
    }

    #[test]
    fn a_thread_that_told_its_stack_keeps_the_work() {
        thread::scope(|scope| {
            let used = thread::Builder::new()
                .stack_size(LARGE_STACK)
                .spawn_scoped(scope, || {
                    tell_stack_size(LARGE_STACK);
                    threads_used(3)
                });
            assert_eq!(used.unwrap().join().unwrap(), 0);
        });
    }

    #[test]
    fn a_panic_on_the_large_stack_reaches_the_caller() {
        let stop: fn() = || panic!("simulated");
        let caught = std::panic::catch_unwind(|| on_a_large_stack(stop));
        assert_eq!(
            caught.unwrap_err().downcast_ref::<&str>(),
            Some(&"simulated")
        );
    }
}
