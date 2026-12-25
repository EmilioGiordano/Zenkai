#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

use std::alloc::System;
use std::io::BufWriter;
use std::path::PathBuf;
use std::process::ExitCode;

use cap::Cap;

// calamine is pure Rust, so all it takes passes here. What does not fit aborts this process
// alone, where memory without a limit would leave the whole machine swapping.
#[global_allocator]
static MEMORY: Cap<System> = Cap::new(System, usize::MAX);

fn main() -> ExitCode {
    zenkai_pdf_host::logging::init();
    let mut arguments = std::env::args_os().skip(1);
    let path = arguments.next().map(PathBuf::from);
    let ceiling = arguments
        .next()
        .and_then(|bytes| bytes.to_str()?.parse::<usize>().ok());
    let (Some(path), Some(ceiling)) = (path, ceiling) else {
        tracing::error!("the values host was started without a file or a memory ceiling");
        return ExitCode::FAILURE;
    };
    if MEMORY.set_limit(ceiling).is_err() {
        tracing::error!(
            ceiling,
            "the values host already holds more than its ceiling"
        );
        return ExitCode::FAILURE;
    }
    if let Err(error) = zenkai_values_host::host::exit_when_stdin_closes() {
        tracing::error!(%error, "the values host could not watch its stdin");
        return ExitCode::FAILURE;
    }
    let mut out = BufWriter::new(std::io::stdout().lock());
    match zenkai_values_host::host::run(&path, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the values host stopped");
            ExitCode::FAILURE
        }
    }
}
