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
                STACK.set(Stack {
                    top: address_on_the_stack(),
                    limit: LARGE_STACK - LARGE_STACK_RESERVE,
                });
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
