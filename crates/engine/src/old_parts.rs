// What a save looks through in the old part of a sheet it writes again.

use std::io;

use ironcalc::base::tell_stack_size;
use zenkai_xlsx_reader::{BasePackage, RowFormulas};

use crate::error::EngineError;
use crate::preflight::ENGINE_STACK_BYTES;

// Runs `write` while another thread checks that nothing around the rows of the old `part` names
// a renamed sheet where no save can follow it. That refuses the save whatever `write` answers.
// Without room for a thread the check goes first.
pub(crate) fn write_while_checking(
    base: &mut BasePackage,
    part: &str,
    write: impl FnOnce() -> Result<(), EngineError>,
    refusal: impl FnOnce(io::Error) -> EngineError,
) -> Result<(), EngineError> {
    let meanwhile = std::thread::scope(|scope| {
        #[cfg(test)]
        if no_threads::is_forced() {
            return Err(write);
        }
        let helper = std::thread::Builder::new()
            .name("zenkai-old-part".to_string())
            .stack_size(ENGINE_STACK_BYTES)
            .spawn_scoped(scope, || {
                tell_stack_size(ENGINE_STACK_BYTES);
                look_through(base, part)
            });
        let helper = match helper {
            Ok(helper) => helper,
            Err(error) => {
                tracing::warn!(%error, %part, "an old part is looked through without a thread");
                return Err(write);
            }
        };
        let written = write();
        let checked = helper
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        Ok((checked, written))
    });
    match meanwhile {
        Ok((checked, written)) => {
            checked.map_err(refusal)?;
            written
        }
        Err(write) => {
            look_through(base, part).map_err(refusal)?;
            write()
        }
    }
}

fn look_through(base: &mut BasePackage, part: &str) -> io::Result<()> {
    base.check_renamed(part, RowFormulas::OfTheModel)
}

// Lets a test save on its thread as if the system had no room for another one.
#[cfg(test)]
pub(crate) mod no_threads {
    use std::cell::Cell;

    thread_local! {
        static FORCED: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn is_forced() -> bool {
        FORCED.get()
    }

    pub(crate) fn with<T>(save: impl FnOnce() -> T) -> T {
        FORCED.set(true);
        let saved = save();
        FORCED.set(false);
        saved
    }
}
