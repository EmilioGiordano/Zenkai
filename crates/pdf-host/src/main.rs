#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

use std::process::ExitCode;

fn main() -> ExitCode {
    zenkai_pdf_host::logging::init();
    if let Err(error) = zenkai_pdf_host::host::memory::keep_under_ceiling() {
        tracing::error!(%error, "the PDF host does not start");
        return ExitCode::FAILURE;
    }
    match zenkai_pdf_host::host::run_stdio() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the PDF host stopped");
            ExitCode::FAILURE
        }
    }
}
