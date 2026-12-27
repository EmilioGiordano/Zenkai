use std::fs::{self, DirEntry};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

// No save takes this long. A process id would not tell: the file may be in a shared folder,
// where another computer is saving it.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

// What killed saves of a file left beside it. A long folder takes time to list, so a save does
// it before it writes: after the rename, another program could change the file before the
// caller notes its size and date.
pub(crate) struct StaleTemps(Vec<PathBuf>);

impl StaleTemps {
    // Only once the same file is saved, which makes them older than what the user has.
    pub(crate) fn remove(self) {
        for path in self.0 {
            if let Err(error) = fs::remove_file(&path) {
                tracing::warn!(?path, %error, "could not remove a leftover temp file");
            }
        }
    }
}

pub(crate) fn stale_temps(path: &Path) -> StaleTemps {
    let (Some(directory), Some(name)) = (
        path.parent(),
        path.file_name().and_then(|name| name.to_str()),
    ) else {
        return StaleTemps(Vec::new());
    };
    let directory = match directory.as_os_str().is_empty() {
        true => Path::new("."),
        false => directory,
    };
    StaleTemps(listed(directory, name).unwrap_or_else(|error| {
        tracing::warn!(?directory, %error, "could not look for leftover temp files");
        Vec::new()
    }))
}

fn listed(directory: &Path, name: &str) -> io::Result<Vec<PathBuf>> {
    let now = SystemTime::now();
    let mut stale = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let is_temp = entry
            .file_name()
            .to_str()
            .is_some_and(|entry| is_temp_of(entry, name));
        if is_temp && is_stale(&entry, now)? {
            stale.push(entry.path());
        }
    }
    Ok(stale)
}

fn is_stale(entry: &DirEntry, now: SystemTime) -> io::Result<bool> {
    let metadata = entry.metadata()?;
    let age = now.duration_since(metadata.modified()?);
    Ok(metadata.is_file() && age.is_ok_and(|age| age > STALE_AFTER))
}

// `~$<name>.<process>.<count>.tmp`, without the count in the first versions.
fn is_temp_of(entry: &str, name: &str) -> bool {
    let numbers = entry
        .strip_prefix("~$")
        .and_then(|rest| rest.strip_prefix(name))
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(".tmp"));
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    numbers.is_some_and(|numbers| match numbers.split_once('.') {
        Some((process, count)) => is_number(process) && is_number(count),
        None => is_number(numbers),
    })
}
