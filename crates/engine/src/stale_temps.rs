use std::fs::{self, DirEntry};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

// No save takes this long. A process id would not tell: the file may be in a shared folder,
// where another computer is saving it.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

// What killed saves of a file left beside it, once the file is saved again and they are older
// than what the user has. On a thread of its own: a long folder takes time to list, and a save
// that waited for it would note the size and date of the file after another program wrote it.
pub(crate) fn remove_stale_temps(saved: &Path) {
    let saved = saved.to_path_buf();
    let started = thread::Builder::new()
        .name("stale-temps".to_string())
        .spawn(move || remove_beside(&saved));
    if let Err(error) = started {
        tracing::warn!(%error, "could not look for leftover temp files");
    }
}

fn remove_beside(saved: &Path) {
    let (Some(directory), Some(name)) = (
        saved.parent(),
        saved.file_name().and_then(|name| name.to_str()),
    ) else {
        return;
    };
    let directory = match directory.as_os_str().is_empty() {
        true => Path::new("."),
        false => directory,
    };
    let stale = match listed(directory, name) {
        Ok(stale) => stale,
        Err(error) => {
            tracing::warn!(?directory, %error, "could not look for leftover temp files");
            return;
        }
    };
    for path in stale {
        if let Err(error) = fs::remove_file(&path) {
            tracing::warn!(?path, %error, "could not remove a leftover temp file");
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn left(directory: &Path, name: &str, modified: SystemTime) -> PathBuf {
        let path = directory.join(name);
        fs::write(&path, b"half a save").unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
        path
    }

    #[test]
    fn only_the_old_temp_files_of_that_name_are_removed() {
        let directory = tempfile::tempdir().unwrap();
        let old = SystemTime::now() - 30 * STALE_AFTER;
        let removed = [
            "~$report.xlsx.4242.0.tmp",
            "~$report.xlsx.7.13.tmp",
            "~$report.xlsx.4242.tmp",
        ]
        .map(|name| left(directory.path(), name, old));
        let mut kept = [
            "report.xlsx",
            "~$report.xlsx",
            "~$report.xlsx.tmp",
            "~$report.xlsx.4242.0.tmp.xlsx",
            "~$report.xlsx.draft.tmp",
            "~$report.xlsx.4242.draft.tmp",
            "~$report.xlsx.4242.0.1.tmp",
            "~$report.xlsx.4242..tmp",
            "~$report.xlsx.-1.0.tmp",
            "~$other.xlsx.4242.0.tmp",
            "~$my report.xlsx.4242.0.tmp",
            "report.xlsx.4242.0.tmp",
        ]
        .map(|name| left(directory.path(), name, old))
        .to_vec();
        // Another computer may be saving the same file of a shared folder.
        let now = SystemTime::now();
        for (name, modified) in [
            ("~$report.xlsx.1.0.tmp", now - STALE_AFTER / 2),
            ("~$report.xlsx.1.1.tmp", now + 2 * STALE_AFTER),
        ] {
            kept.push(left(directory.path(), name, modified));
        }
        remove_beside(&directory.path().join("report.xlsx"));
        for path in removed {
            assert!(!path.exists(), "{path:?}");
        }
        for path in kept {
            assert!(path.exists(), "{path:?}");
        }
    }

    #[test]
    fn a_folder_that_is_gone_is_no_error() {
        let directory = tempfile::tempdir().unwrap();
        remove_beside(&directory.path().join("gone").join("report.xlsx"));
    }
}
