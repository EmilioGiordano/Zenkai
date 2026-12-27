#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use zenkai_engine::{
    Engine, SaveTarget, Workbook, save_xlsx, write_atomic, write_atomic_streaming,
};
use zenkai_types::{CellPos, SheetId};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn left(directory: &Path, name: &str, age: Duration) -> PathBuf {
    let path = directory.join(name);
    fs::write(&path, b"half a save").unwrap();
    let file = File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
    path
}

// The clean-up runs on a thread of its own.
fn is_removed(path: &Path) -> bool {
    (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        !path.exists()
    })
}

fn save(path: &Path) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), "1").unwrap();
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

#[test]
fn a_save_removes_what_a_killed_one_left_of_the_same_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("report.xlsx");
    let leftovers = [
        "~$report.xlsx.4242.0.tmp",
        "~$report.xlsx.7.13.tmp",
        "~$report.xlsx.4242.tmp",
    ]
    .map(|name| left(directory.path(), name, 2 * DAY));
    save(&path);
    assert!(path.exists());
    for leftover in leftovers {
        assert!(is_removed(&leftover), "{leftover:?}");
    }
}

#[test]
fn every_way_to_write_a_file_removes_its_leftovers() {
    let directory = tempfile::tempdir().unwrap();
    let whole = left(directory.path(), "~$notes.md.4242.0.tmp", 2 * DAY);
    write_atomic(&directory.path().join("notes.md"), b"text", |_| Ok(())).unwrap();
    assert!(is_removed(&whole));
    let streamed = left(directory.path(), "~$data.csv.4242.0.tmp", 2 * DAY);
    write_atomic_streaming(&directory.path().join("data.csv"), |out| {
        out.write_all(b"1,2").unwrap();
        Ok(())
    })
    .unwrap();
    assert!(is_removed(&streamed));
}

#[test]
fn a_write_that_fails_removes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let leftover = left(directory.path(), "~$data.csv.4242.0.tmp", 2 * DAY);
    let failed = write_atomic(&directory.path().join("data.csv"), b"1", |_| {
        Err(zenkai_engine::EngineError::VerifyFailed("no".to_string()))
    });
    assert!(failed.is_err());
    std::thread::sleep(Duration::from_millis(500));
    assert!(leftover.exists());
}
