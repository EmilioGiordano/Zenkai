// What a save looks through in the old part of a sheet it writes again.

use std::io;

use zenkai_xlsx_reader::{BasePackage, RowFormulas};

use crate::error::EngineError;
use crate::preflight::ENGINE_STACK_BYTES;

// Runs `write` while another thread checks that nothing around the rows of the old `part` names
// a renamed sheet where no save can follow it. That refuses the save whatever `write` answers.
pub(crate) fn write_while_checking(
    base: &mut BasePackage,
    part: &str,
    write: impl FnOnce() -> Result<(), EngineError>,
    refusal: impl FnOnce(io::Error) -> EngineError,
) -> Result<(), EngineError> {
    std::thread::scope(|scope| {
        let check = std::thread::Builder::new()
            .name("zenkai-old-part".to_string())
            .stack_size(ENGINE_STACK_BYTES)
            .spawn_scoped(scope, || base.check_renamed(part, RowFormulas::OfTheModel))
            .map_err(|e| EngineError::Rejected(format!("could not start a thread: {e}")))?;
        let written = write();
        check
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            .map_err(refusal)?;
        written
    })
}
