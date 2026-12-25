// Spec: a save that cannot write its new file says so with the system's reason, wherever it
// stops, and never blames the file the unchanged parts are copied from.
use std::fs::File;
use std::io::{self, BufWriter, Cursor, Seek, SeekFrom, Write};
use std::path::Path;

use zenkai_types::{CellPos, SheetId, SheetZoom};

use super::{Plan, SaveTarget, save_xlsx, watching_writes, write_plan, write_temp};
use crate::error::EngineError;
use crate::save_patch::Refused;
use crate::workbook::{Engine, Workbook};

struct FullDisk {
    inner: Cursor<Vec<u8>>,
    room: u64,
}

impl Write for FullDisk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.inner.position() + bytes.len() as u64 > self.room {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl Seek for FullDisk {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

fn saved_book(path: &Path) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (1..=2000)
        .map(|row| vec![row.to_string(), format!("=A{row}*2"), format!("text {row}")])
        .collect();
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    book
}

fn written(book: &Workbook, path: &Path, room: u64) -> Result<u64, EngineError> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    assert!(
        matches!(snapshot.plan, Plan::Patch(_)),
        "copies from the file"
    );
    let disk = BufWriter::new(FullDisk {
        inner: Cursor::new(Vec::new()),
        room,
    });
    let (mut disk, _) = watching_writes(disk, path, |disk| {
        write_plan(snapshot.plan, disk, &mut Refused::default())
    })?;
    disk.flush().unwrap();
    Ok(disk.get_ref().inner.get_ref().len() as u64)
}

fn assert_every_stop_is_a_failed_write(book: &Workbook, path: &Path) {
    let size = written(book, path, u64::MAX).unwrap();
    // The last buffer is flushed by the caller, which reports it on its own.
    let last = size - size.min(8 * 1024) - 1;
    for step in 0..=20 {
        let room = last * step / 20;
        let stopped = written(book, path, room);
        assert!(
            matches!(&stopped, Err(EngineError::Write { source, .. })
                if source.kind() == io::ErrorKind::StorageFull),
            "room for {room} of {size}: {stopped:?}"
        );
    }
}

#[test]
fn a_full_disk_while_rows_are_copied_is_a_failed_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = saved_book(&path);
    book.set_input(SheetId(0), CellPos::default(), "changed")
        .unwrap();
    assert_every_stop_is_a_failed_write(&book, &path);
}

#[test]
fn a_full_disk_while_a_zoom_is_written_is_a_failed_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = saved_book(&path);
    let key = book.sheet_key(SheetId(0)).unwrap();
    book.set_zoom(key, SheetZoom::new(150).unwrap());
    assert_every_stop_is_a_failed_write(&book, &path);
}

// A file open only for reading refuses every write with an error of the system.
#[test]
fn a_file_that_cannot_be_written_fails_the_save_with_the_error_of_the_system() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = saved_book(&path);
    book.set_input(SheetId(0), CellPos::default(), "changed")
        .unwrap();
    let temp = dir.path().join("temp.xlsx");
    std::fs::write(&temp, b"").unwrap();
    let read_only = BufWriter::new(File::open(&temp).unwrap());
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let mut refused = Refused::default();
    let failed = write_temp(snapshot.plan, read_only, &temp, &mut refused);
    assert!(
        matches!(&failed, Err(EngineError::Write { path, source })
            if *path == temp && source.raw_os_error().is_some()),
        "{failed:?}"
    );
    assert!(refused.rows.is_empty(), "the sheet can still be copied");
}

#[test]
fn a_damaged_file_is_not_a_failed_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = saved_book(&path);
    book.set_input(SheetId(0), CellPos::default(), "changed")
        .unwrap();
    std::fs::write(&path, b"not a workbook").unwrap();
    let refused = written(&book, &path, u64::MAX);
    assert!(
        matches!(refused, Err(EngineError::BaseUnusable { .. })),
        "{refused:?}"
    );
}
