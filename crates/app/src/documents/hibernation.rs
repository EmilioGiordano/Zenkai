use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{Engine, Stamp, Workbook};
use zenkai_types::{CellPos, SheetId, SheetZoom, WorkbookId};

use super::test_support::*;
use super::{Documents, Dumped, Loaded, Provenance};
use crate::document::{self, FileJob};
use crate::entry::Entry;
use crate::pending_save::{AfterJob, JobEnd};

fn cell(workbook: &Workbook) -> String {
    workbook.cell(SheetId(0), CellPos::default()).text
}

// Two workbooks: the first, off screen, holds the edit "42" and an autosave copy that has it.
fn with_unsaved_work() -> (Documents, WorkbookId, tempfile::TempDir) {
    let mut documents = busy();
    let mut book = blank();
    book.set_input(SheetId(0), CellPos::default(), "42")
        .unwrap();
    let id = documents.open(book, Some(PathBuf::from("a.xlsx")), Vec::new());
    open_file(&mut documents, "b.xlsx");
    let document = documents.get_mut(id).unwrap();
    document.dirty = true;
    document.recovery_written(document.edit_count());
    (documents, id, tempfile::tempdir().unwrap())
}

fn dump_of(
    documents: &mut Documents,
    id: WorkbookId,
    dir: &tempfile::TempDir,
) -> Option<(Dumped, PathBuf)> {
    let claim = documents.begin_hibernation(id)?;
    let dump = dir.path().join("a.zkh");
    let kept = document::write_hibernation(&claim.workbook, &dump).unwrap();
    let dumped = Dumped {
        generation: claim.generation,
        edits: claim.edits,
        recovery: Some(dir.path().join("autosave.xlsx")),
        dump: dump.clone(),
        kept,
    };
    Some((dumped, dump))
}

// The recovery copy is what comes back after a restart, so it must have the zoom too.
#[test]
fn unsaved_work_whose_copy_misses_a_zoom_waits_for_the_next_copy() {
    let (mut documents, id, _dir) = with_unsaved_work();
    let document = documents.get_mut(id).unwrap();
    assert!(document.recovery_is_current());
    document.set_zoom(SheetZoom::new(150).unwrap());
    assert!(!document.recovery_is_current());
    assert!(document.has_recovery_copy());
    assert!(!document.can_hibernate());
    document.recovery_written(document.edit_count());
    assert!(document.recovery_is_current());
    assert!(document.can_hibernate());
}

#[test]
fn a_recovery_copy_begun_before_a_zoom_is_not_current() {
    let (mut documents, id, _dir) = with_unsaved_work();
    let document = documents.get_mut(id).unwrap();
    let copied = document.zooms().all();
    document.set_zoom(SheetZoom::new(150).unwrap());
    document.recovery_written(document.edit_count());
    document.compare_recovery_zooms(&copied);
    assert!(!document.recovery_is_current());
    document.compare_recovery_zooms(&[SheetZoom::new(150).unwrap()]);
    assert!(document.recovery_is_current());
}

#[test]
fn unsaved_work_leaves_memory_as_a_link_and_comes_back_with_its_history() {
    let (mut documents, id, dir) = with_unsaved_work();
    let (dumped, dump) = dump_of(&mut documents, id, &dir).unwrap();
    assert!(documents.finish_hibernation(id, dumped));
    assert!(documents.get(id).is_none());
    let Some(Entry::Link(link)) = documents.entry(id) else {
        panic!("expected a link");
    };
    assert!(link.dirty);
    assert_eq!(link.recovery, Some(dir.path().join("autosave.xlsx")));
    let hibernation = link.rested.as_ref().unwrap().hibernation.as_ref().unwrap();
    assert!(dump.exists());

    let woken = Workbook::wake(&hibernation.dump, &hibernation.kept).unwrap();
    documents.start_loading(id);
    documents.install(Loaded {
        id,
        workbook: woken,
        unsupported: Vec::new(),
        read_only: false,
        origin: FileOrigin::Local,
        provenance: Provenance::Dump,
        csv: None,
    });
    let document = documents.get_mut(id).unwrap();
    assert!(document.dirty);
    assert_eq!(document.restored, None);
    assert!(document.recovery_is_current());
    assert!(document.has_recovery_copy());
    let mut workbook = document.workbook_mut().unwrap();
    assert_eq!(cell(&workbook), "42");
    workbook.undo().unwrap();
    assert_eq!(cell(&workbook), "");
}

#[test]
fn a_workbook_that_wakes_remembers_whether_it_told_its_open_warnings() {
    for announced in [false, true] {
        let (mut documents, id, dir) = with_unsaved_work();
        let document = documents.get_mut(id).unwrap();
        document.announced = announced;
        document.rules_left_out_told = !announced;
        let (dumped, dump) = dump_of(&mut documents, id, &dir).unwrap();
        let woken = Workbook::wake(&dump, &dumped.kept).unwrap();
        assert!(documents.finish_hibernation(id, dumped));
        documents.start_loading(id);
        documents.install(Loaded {
            id,
            workbook: woken,
            unsupported: Vec::new(),
            read_only: false,
            origin: FileOrigin::Local,
            provenance: Provenance::Dump,
            csv: None,
        });
        let document = documents.get(id).unwrap();
        assert_eq!(document.announced, announced);
        assert_eq!(document.rules_left_out_told, !announced);
    }
}

#[test]
fn a_workbook_that_leaves_memory_is_handed_back_to_be_freed_elsewhere() {
    let (mut documents, id, dir) = with_unsaved_work();
    assert!(documents.take_retired().is_empty());
    let (dumped, _) = dump_of(&mut documents, id, &dir).unwrap();
    assert!(documents.finish_hibernation(id, dumped));
    let retired = documents.take_retired();
    assert_eq!(retired.len(), 1);
    assert_eq!(std::sync::Arc::strong_count(&retired[0]), 1);
    assert!(documents.take_retired().is_empty());

    let clean = open_file(&mut documents, "c.xlsx");
    open_file(&mut documents, "d.xlsx");
    assert!(documents.unload(clean));
    assert_eq!(documents.take_retired().len(), 1);
}

#[test]
fn an_edit_while_the_dump_is_written_keeps_the_workbook_in_memory() {
    let (mut documents, id, dir) = with_unsaved_work();
    let (dumped, _) = dump_of(&mut documents, id, &dir).unwrap();
    documents
        .get_mut(id)
        .unwrap()
        .queue_in_test(Box::new(|_| Ok(())));
    assert!(!documents.finish_hibernation(id, dumped));
    assert!(documents.get(id).is_some());
    assert_eq!(documents.get(id).unwrap().file_job(), FileJob::Idle);
}

#[test]
fn a_save_pressed_while_the_dump_is_written_keeps_the_workbook_in_memory() {
    let (mut documents, id, dir) = with_unsaved_work();
    let (dumped, _) = dump_of(&mut documents, id, &dir).unwrap();
    documents.get_mut(id).unwrap().request_save();
    let generation = dumped.generation;
    assert!(!documents.finish_hibernation(id, dumped));
    assert!(documents.get(id).unwrap().has_pending_save());
    let document = documents.get_mut(id).unwrap();
    assert_eq!(
        document.settle_save(generation, JobEnd::Autosaved),
        AfterJob::SaveAgain
    );
    assert!(!document.has_pending_save());
}

#[test]
fn a_save_pressed_while_a_failed_dump_is_written_is_still_owed() {
    let (mut documents, id, _dir) = with_unsaved_work();
    let claim = documents.begin_hibernation(id).unwrap();
    documents.get_mut(id).unwrap().request_save();
    documents.abandon_hibernation(id, claim.generation, true);
    let document = documents.get_mut(id).unwrap();
    assert!(document.has_pending_save());
    assert_eq!(
        document.settle_save(claim.generation, JobEnd::Autosaved),
        AfterJob::SaveAgain
    );
    assert!(!document.has_pending_save());
}

#[test]
fn a_workbook_with_a_save_waiting_is_not_offered() {
    let (mut documents, id, _dir) = with_unsaved_work();
    documents.get_mut(id).unwrap().request_save();
    assert!(documents.begin_hibernation(id).is_none());
}

#[test]
fn a_workbook_that_came_on_screen_while_the_dump_was_written_stays() {
    let (mut documents, id, dir) = with_unsaved_work();
    let (dumped, _) = dump_of(&mut documents, id, &dir).unwrap();
    assert!(documents.activate(id));
    assert!(!documents.finish_hibernation(id, dumped));
    assert_eq!(documents.active_id(), Some(id));
}

#[test]
fn only_off_screen_idle_workbooks_with_a_current_recovery_copy_are_offered() {
    let (mut documents, id, _dir) = with_unsaved_work();
    let active = documents.active_id().unwrap();
    assert!(documents.begin_hibernation(active).is_none());

    documents
        .get_mut(id)
        .unwrap()
        .queue_in_test(Box::new(|_| Ok(())));
    let (shared, edits) = documents.get_mut(id).unwrap().take_batch().unwrap();
    assert!(document::run_batch_serving(&shared, edits, None).is_empty());
    let generation = documents.get(id).unwrap().generation();
    assert!(documents.get_mut(id).unwrap().finish_batch(generation));
    assert!(
        documents.begin_hibernation(id).is_none(),
        "the recovery copy misses the last edit"
    );

    let document = documents.get_mut(id).unwrap();
    document.recovery_written(document.edit_count());
    assert!(documents.begin_hibernation(id).is_some());

    let clean = open_file(&mut documents, "c.xlsx");
    open_file(&mut documents, "d.xlsx");
    assert!(
        !documents
            .begin_hibernation(clean)
            .unwrap()
            .holds_unsaved_work,
        "a saved workbook is offered too, without a recovery copy"
    );
}

#[test]
fn a_failed_dump_is_not_tried_again_until_the_work_changes() {
    let (mut documents, id, _dir) = with_unsaved_work();
    let claim = documents.begin_hibernation(id).unwrap();
    assert!(
        documents.begin_hibernation(id).is_none(),
        "one job at a time"
    );
    documents.abandon_hibernation(id, claim.generation, true);
    assert!(documents.begin_hibernation(id).is_none());
    documents
        .get_mut(id)
        .unwrap()
        .queue_in_test(Box::new(|_| Ok(())));
    let (shared, edits) = documents.get_mut(id).unwrap().take_batch().unwrap();
    assert!(document::run_batch_serving(&shared, edits, None).is_empty());
    let generation = documents.get(id).unwrap().generation();
    assert!(documents.get_mut(id).unwrap().finish_batch(generation));
    let document = documents.get_mut(id).unwrap();
    document.recovery_written(document.edit_count());
    assert!(documents.begin_hibernation(id).is_some());
}

#[test]
fn a_saved_workbook_that_could_not_rest_is_not_offered_again_until_it_changes() {
    let (mut documents, id, _dir) = with_saved_work();
    let claim = documents.begin_hibernation(id).unwrap();
    documents.abandon_hibernation(id, claim.generation, false);
    assert!(documents.get(id).unwrap().can_dump());
    documents.get_mut(id).unwrap().hibernation_failed();
    assert!(!documents.get(id).unwrap().can_dump());
    assert!(documents.begin_hibernation(id).is_none());
}

#[test]
fn a_workbook_being_waited_for_is_never_hibernated() {
    let (mut documents, id, _dir) = with_unsaved_work();
    documents.want(id, super::Intent::Switch);
    assert!(documents.begin_hibernation(id).is_none());
}

fn with_saved_work() -> (Documents, WorkbookId, tempfile::TempDir) {
    let mut documents = busy();
    let mut book = blank();
    book.set_input(SheetId(0), CellPos::default(), "42")
        .unwrap();
    let id = documents.open(book, Some(PathBuf::from("a.xlsx")), Vec::new());
    open_file(&mut documents, "b.xlsx");
    (documents, id, tempfile::tempdir().unwrap())
}

fn dump_saved(
    documents: &mut Documents,
    id: WorkbookId,
    dir: &tempfile::TempDir,
) -> Option<Dumped> {
    let claim = documents.begin_hibernation(id)?;
    assert!(!claim.holds_unsaved_work);
    let dump = dir.path().join("a.zkh");
    let kept = document::write_hibernation(&claim.workbook, &dump).unwrap();
    Some(Dumped {
        generation: claim.generation,
        edits: claim.edits,
        recovery: None,
        dump,
        kept,
    })
}

#[test]
fn a_saved_workbook_rests_as_a_link_without_a_recovery_copy_and_keeps_its_history() {
    let (mut documents, id, dir) = with_saved_work();
    let dumped = dump_saved(&mut documents, id, &dir).unwrap();
    assert!(documents.finish_hibernation(id, dumped));
    let Some(Entry::Link(link)) = documents.entry(id) else {
        panic!("expected a link");
    };
    assert!(!link.dirty);
    assert_eq!(link.recovery, None);
    assert_eq!(link.path, Some(PathBuf::from("a.xlsx")));
    let hibernation = link.rested.as_ref().unwrap().hibernation.as_ref().unwrap();

    let woken = Workbook::wake(&hibernation.dump, &hibernation.kept).unwrap();
    documents.start_loading(id);
    documents.install(Loaded {
        id,
        workbook: woken,
        unsupported: Vec::new(),
        read_only: false,
        origin: FileOrigin::Local,
        provenance: Provenance::Dump,
        csv: None,
    });
    let document = documents.get_mut(id).unwrap();
    assert!(!document.dirty);
    let mut workbook = document.workbook_mut().unwrap();
    assert_eq!(cell(&workbook), "42");
    workbook.undo().unwrap();
    assert_eq!(cell(&workbook), "");
}

#[test]
fn a_saved_workbook_with_a_save_waiting_is_not_offered() {
    let (mut documents, id, _dir) = with_saved_work();
    documents.get_mut(id).unwrap().request_save();
    assert!(documents.get(id).unwrap().has_pending_save());
    assert!(documents.begin_hibernation(id).is_none());
}

#[test]
fn an_agent_touching_a_background_workbook_restarts_its_idle_clock() {
    let (mut documents, id, _dir) = with_saved_work();
    let before = documents.get(id).unwrap().last_used;
    std::thread::sleep(std::time::Duration::from_millis(5));
    documents.touch(id);
    assert!(documents.get(id).unwrap().last_used > before);
}

#[test]
fn the_workbook_on_screen_steps_aside_to_rest_and_comes_back_when_asked() {
    let (mut documents, id, dir) = with_saved_work();
    assert!(documents.activate(id));
    assert!(documents.can_step_aside());
    assert_eq!(documents.step_aside_active(), Some(id));
    assert_eq!(documents.shown_id(), None);
    assert_eq!(documents.stepped_aside(), Some(id));
    assert!(
        documents
            .snapshot(true, Default::default(), |_| None)
            .spaces
            .iter()
            .flat_map(|space| &space.files)
            .any(|file| file.active),
        "the session still remembers the tab that was on screen"
    );

    let dumped = dump_saved(&mut documents, id, &dir).unwrap();
    assert!(documents.finish_hibernation(id, dumped));
    assert_eq!(documents.take_stepped_aside(), Some(id));
    assert_eq!(documents.take_stepped_aside(), None);
    assert!(matches!(documents.entry(id), Some(Entry::Link(_))));
}

#[test]
fn a_workbook_that_took_the_screen_while_another_rested_is_not_pushed_off_by_the_wake() {
    let (mut documents, id, _dir) = with_saved_work();
    assert!(documents.activate(id));
    documents.step_aside_active().unwrap();
    open_file(&mut documents, "c.xlsx");
    assert_eq!(documents.stepped_aside(), None);
    assert_eq!(documents.take_stepped_aside(), None);
}

#[test]
fn nothing_steps_aside_while_a_workbook_is_being_waited_for() {
    let (mut documents, id, _dir) = with_saved_work();
    assert!(documents.activate(id));
    let other = open_file(&mut documents, "d.xlsx");
    documents.want(other, super::Intent::Switch);
    assert!(!documents.can_step_aside());
    assert_eq!(documents.step_aside_active(), None);
}

#[test]
fn a_workbook_that_dropped_steps_rests_and_wakes_at_the_same_place_in_its_history() {
    let (mut documents, id, dir) = with_unsaved_work();
    {
        let mut workbook = documents.get(id).unwrap().workbook_mut().unwrap();
        workbook.limit_undo_history(1);
        workbook
            .set_input(SheetId(0), CellPos::default(), "43")
            .unwrap();
    }
    let (dumped, _) = dump_of(&mut documents, id, &dir).unwrap();
    assert!(documents.finish_hibernation(id, dumped));
    let Some(Entry::Link(link)) = documents.entry(id) else {
        panic!("expected a link");
    };
    assert!(link.dirty);
    let hibernation = link.rested.as_ref().unwrap().hibernation.as_ref().unwrap();
    let mut woken = Workbook::wake(&hibernation.dump, &hibernation.kept).unwrap();
    assert_eq!(cell(&woken), "43");
    for _ in 0..2 {
        woken.undo().unwrap();
        assert_eq!(cell(&woken), "42");
        assert!(!woken.can_undo());
    }

    let copy = dir.path().join("copy.xlsx");
    crate::recovery::write(
        woken
            .save_snapshot(&copy, zenkai_engine::SaveTarget::Copy)
            .unwrap(),
    )
    .unwrap();
    let recovered = zenkai_engine::open_xlsx(&copy).unwrap().workbook;
    assert_eq!(cell(&recovered), "42");
    woken.redo().unwrap();
    assert_eq!(cell(&woken), "43");
}

// Its strings are in a form a save cannot add to, so a save never copies from it.
fn write_a_file_no_save_copies_from(path: &Path) {
    let mut book = blank();
    book.set_input(SheetId(0), CellPos::default(), "text")
        .unwrap();
    let plain = path.with_file_name("plain.xlsx");
    zenkai_engine::save_xlsx(
        book.save_snapshot(&plain, zenkai_engine::SaveTarget::Copy)
            .unwrap(),
    )
    .unwrap();
    let mut from = zip::ZipArchive::new(std::fs::File::open(&plain).unwrap()).unwrap();
    let mut to = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let mut replaced = 0;
    for index in 0..from.len() {
        let mut part = from.by_index(index).unwrap();
        let name = part.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        if name == "xl/sharedStrings.xml" {
            let xml = String::from_utf8(bytes).unwrap();
            replaced += xml.matches(">text<").count();
            bytes = xml.replace(">text<", "><![CDATA[text]]><").into_bytes();
        }
        to.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        to.write_all(&bytes).unwrap();
    }
    to.finish().unwrap();
    assert_eq!(replaced, 1);
}

#[test]
fn a_rested_workbook_knows_its_file_also_when_no_save_can_copy_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.xlsx");
    write_a_file_no_save_copies_from(&path);
    let opened = zenkai_engine::open_xlsx(&path).unwrap();
    assert_eq!(cell(&opened.workbook), "text");
    let mut documents = busy();
    let id = documents.open(opened.workbook, Some(path.clone()), opened.unsupported);
    open_file(&mut documents, "b.xlsx");
    let (dumped, _) = dump_of(&mut documents, id, &dir).unwrap();
    assert!(documents.finish_hibernation(id, dumped));
    let Some(Entry::Link(link)) = documents.entry(id) else {
        panic!("expected a link");
    };
    let file = link.rested.as_ref().unwrap().file;
    assert!(!file.changed(Stamp::of(&path).unwrap()));

    std::fs::write(&path, b"other").unwrap();
    assert!(file.changed(Stamp::of(&path).unwrap()));
}
