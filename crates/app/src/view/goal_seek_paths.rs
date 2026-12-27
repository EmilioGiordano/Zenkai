use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::{ClipboardItem, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range, SheetId};

use super::error_convert::ScanKind;
use super::goal_seek::Session;
use super::harness::Harness;
use super::{Overwrite, SAVE_AGAIN_POLL};
use crate::actions;
use crate::csv_options::CsvBinding;
use crate::document::{ChangedFile, FileJob};
use crate::pending_save::{AfterJob, JobEnd};
use crate::recovery;
use crate::whole_history;
use zenkai_i18n::t;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1 holds 2 and B1 triples it, so B1 reaches 12 when A1 is 4.
fn tripled() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "2").unwrap();
    book.set_input(SHEET, at("B1"), "=A1*3").unwrap();
    book
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn shown(app: &mut Harness<'_>, a1: &str) -> String {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).text)
}

fn in_status(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| matches!(workspace.goal_seek, Session::Status(_)))
}

fn is_idle(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| matches!(workspace.goal_seek, Session::Idle))
}

fn type_into_entry(app: &mut Harness<'_>, to: &str, by: &str) {
    app.update_in(|workspace, window, cx| {
        let Session::Entry(entry) = &workspace.goal_seek else {
            panic!("the Goal Seek dialog is open");
        };
        let (to, by) = (to.to_string(), by.to_string());
        entry
            .to
            .update(cx, |state, cx| state.set_value(to, window, cx));
        entry
            .by
            .update(cx, |state, cx| state.set_value(by, window, cx));
    });
}

// Opens Goal Seek on B1 and runs it until the status dialog shows.
fn solve_b1_to_twelve(app: &mut Harness<'_>) {
    app.select("B1");
    app.dispatch(actions::GoalSeek);
    type_into_entry(app, "12", "A1");
    app.dispatch(actions::ApplyGoalSeek);
    assert!(in_status(app), "the status dialog is showing");
}

fn solved(app: &mut Harness<'_>) -> bool {
    let input: f64 = app.input("A1").parse().unwrap();
    (input - 4.0).abs() < 1e-6 && shown(app, "B1") == "12"
}

#[gpui_kit::test]
fn the_sheet_shows_the_solution_while_the_status_dialog_is_open(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    solve_b1_to_twelve(&mut app);
    assert!(solved(&mut app), "A1 is {}", app.input("A1"));
}

#[gpui_kit::test]
fn cancel_puts_the_old_values_back_and_leaves_nothing_in_the_history(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::CloseGoalSeek);
    assert!(is_idle(&mut app));
    assert_eq!(app.input("A1"), "2");
    assert_eq!(shown(&mut app, "B1"), "6");
    assert_eq!(undo_depth(&mut app), depth, "the history is as it was");
}

#[gpui_kit::test]
fn cancel_keeps_every_older_step_when_the_preview_passed_the_limit(cx: &mut TestAppContext) {
    let mut book = tripled();
    whole_history::fill(&mut book);
    let mut app = Harness::open(cx, book);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::CloseGoalSeek);
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        whole_history::assert_whole(&mut document.workbook_mut().unwrap());
    });
}

#[gpui_kit::test]
fn cancel_leaves_a_clean_document_unmodified(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::CloseGoalSeek);
    let dirty = app.update(|workspace, _| workspace.documents.active().is_some_and(|d| d.dirty));
    assert!(!dirty);
}

#[gpui_kit::test]
fn ok_keeps_the_solution_as_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::KeepGoalSeek);
    assert!(is_idle(&mut app));
    assert!(solved(&mut app));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(app.input("A1"), "2");
    assert_eq!(shown(&mut app, "B1"), "6");
}

fn paste(app: &mut Harness<'_>, text: &str) {
    app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_string())));
    app.dispatch(actions::Paste);
}

fn back_as_it_was(app: &mut Harness<'_>, depth: usize) {
    assert!(is_idle(app));
    assert_eq!(app.input("A1"), "2");
    assert_eq!(app.input("B1"), "=A1*3");
    assert_eq!(undo_depth(app), depth, "the history is as it was");
}

#[gpui_kit::test]
fn a_paste_while_the_status_is_open_is_refused_and_cancel_undoes_only_the_preview(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    paste(&mut app, "9");
    assert!(in_status(&mut app));
    assert_eq!(app.input("B1"), "=A1*3");
    assert_eq!(
        undo_depth(&mut app),
        depth + 1,
        "only the preview is in the history"
    );
    app.dispatch(actions::CloseGoalSeek);
    back_as_it_was(&mut app, depth);
}

#[gpui_kit::test]
fn bold_while_the_status_is_open_is_refused(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::ToggleBold);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.dispatch(actions::CloseGoalSeek);
    back_as_it_was(&mut app, depth);
}

#[gpui_kit::test]
fn undo_and_redo_while_the_status_is_open_do_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.undo();
    assert!(solved(&mut app), "undo left the preview in place");
    app.dispatch(actions::Redo);
    assert!(solved(&mut app));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.dispatch(actions::CloseGoalSeek);
    back_as_it_was(&mut app, depth);
}

fn two_sheets() -> Workbook {
    let mut book = tripled();
    book.add_sheet().unwrap();
    book
}

#[gpui_kit::test]
fn switching_sheet_while_the_status_is_open_takes_the_preview_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_sheets());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::NextSheet);
    assert!(is_idle(&mut app));
    assert_eq!(
        app.with_workbook(|workbook, _| workbook.input(SHEET, at("A1"))),
        "2"
    );
    assert_eq!(undo_depth(&mut app), depth, "the history is as it was");
}

fn book_on_disk(directory: &Path) -> (Workbook, PathBuf) {
    let path = directory.join("book.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 2.0).unwrap();
    sheet.write_formula(0, 1, "=A1*3").unwrap();
    source.save(&path).unwrap();
    (zenkai_engine::open_xlsx(&path).unwrap().workbook, path)
}

fn open_saved_book<'a>(cx: &'a mut TestAppContext, directory: &Path) -> (Harness<'a>, PathBuf) {
    let (book, path) = book_on_disk(directory);
    let mut app = Harness::open(cx, book);
    let file = path.clone();
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().unwrap();
        workspace.documents.get_mut(id).unwrap().path = Some(file);
    });
    (app, path)
}

fn stored_a1(path: &Path) -> String {
    zenkai_engine::open_xlsx(path)
        .unwrap()
        .workbook
        .input(SHEET, at("A1"))
}

#[gpui_kit::test]
fn save_while_the_status_is_open_is_refused_and_the_file_keeps_the_old_value(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, path) = open_saved_book(cx, directory.path());
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::Save);
    assert!(in_status(&mut app));
    assert_eq!(
        stored_a1(&path),
        "2",
        "the preview was not written to the file"
    );
    assert!(
        app.notice_texts()
            .contains(&t!("goal.finish_first").to_string())
    );
    app.dispatch(actions::CloseGoalSeek);
    assert_eq!(app.input("A1"), "2");
}

#[gpui_kit::test]
fn save_as_while_the_status_is_open_is_refused(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, _) = open_saved_book(cx, directory.path());
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::SaveAs);
    assert!(in_status(&mut app));
    assert!(
        app.notice_texts()
            .contains(&t!("goal.finish_first").to_string())
    );
}

// The end of an autosave that was running when Save was pressed.
fn end_the_autosave(app: &mut Harness<'_>) {
    app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        let document = workspace.documents.get_mut(id).unwrap();
        let generation = document.generation();
        document.end_file_job(generation);
        assert_eq!(
            document.settle_save(generation, JobEnd::Autosaved),
            AfterJob::SaveAgain
        );
        workspace.save_again(id, window, cx);
    });
    app.settle();
}

#[gpui_kit::test]
fn a_save_that_waited_does_not_write_the_preview(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, path) = open_saved_book(cx, directory.path());
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().unwrap();
        let document = workspace.documents.get_mut(id).unwrap();
        assert!(document.begin_file_job(FileJob::Autosaving).is_some());
    });
    app.dispatch(actions::Save);
    solve_b1_to_twelve(&mut app);
    end_the_autosave(&mut app);
    assert!(in_status(&mut app));
    assert_eq!(stored_a1(&path), "2", "the file has no preview");
    assert!(
        app.notice_texts()
            .contains(&t!("goal.finish_first").to_string())
    );
    app.dispatch(actions::KeepGoalSeek);
    app.dispatch(actions::Save);
    let stored: f64 = stored_a1(&path).parse().unwrap();
    assert!((stored - 4.0).abs() < 1e-6, "the next save writes {stored}");
}

fn assert_save_refused(app: &mut Harness<'_>, case: &str) {
    assert!(in_status(app), "{case}");
    assert!(
        app.notice_texts()
            .contains(&t!("goal.finish_first").to_string()),
        "{case}"
    );
    app.dispatch(actions::CloseGoalSeek);
    assert_eq!(app.input("A1"), "2", "{case}");
}

#[gpui_kit::test]
fn a_solution_found_while_a_save_runs_waits_for_its_end(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let generation = app.update(|workspace, _| {
        let document = workspace.documents.active_mut().unwrap();
        assert!(document.begin_file_job(FileJob::Saving).is_some());
        document.generation()
    });
    app.select("B1");
    app.dispatch(actions::GoalSeek);
    type_into_entry(&mut app, "12", "A1");
    app.dispatch(actions::ApplyGoalSeek);
    app.advance(SAVE_AGAIN_POLL * 2);
    assert!(!in_status(&mut app));
    assert_eq!(app.input("A1"), "2", "the running save reads no preview");
    app.update(|workspace, _| {
        let document = workspace.documents.active_mut().unwrap();
        document.end_file_job(generation);
    });
    app.advance(SAVE_AGAIN_POLL * 2);
    assert!(in_status(&mut app));
    assert!(solved(&mut app));
}

#[gpui_kit::test]
fn a_file_dialog_answered_over_the_preview_writes_no_file(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, path) = open_saved_book(cx, directory.path());
    for name in ["copy.xlsx", "copy.csv", "book.xlsx"] {
        app.dispatch(actions::SaveAs);
        solve_b1_to_twelve(&mut app);
        let target = directory.path().join(name);
        app.choose_new_path(&target);
        assert_eq!(target.exists(), target == path, "{name}");
        assert_eq!(stored_a1(&path), "2", "{name}");
        assert_save_refused(&mut app, name);
    }
}

#[gpui_kit::test]
fn replacing_an_existing_file_over_the_preview_keeps_that_file(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, path) = open_saved_book(cx, directory.path());
    let other = directory.path().join("other.xlsx");
    std::fs::copy(&path, &other).unwrap();
    app.dispatch(actions::SaveAs);
    solve_b1_to_twelve(&mut app);
    // The name without its extension, so the question comes from Zenkai.
    app.choose_new_path(&directory.path().join("other"));
    app.answer_prompt(t!("button.replace"));
    assert_eq!(stored_a1(&other), "2");
    assert_save_refused(&mut app, "replace");
}

#[gpui_kit::test]
fn replacing_a_changed_file_over_the_preview_keeps_that_file(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let (mut app, path) = open_saved_book(cx, directory.path());
    solve_b1_to_twelve(&mut app);
    let target = path.clone();
    app.update_in_window(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        workspace.confirm_changed_file(id, target, Overwrite::InPlace, window, cx);
    });
    app.answer_prompt(t!("button.replace"));
    assert_eq!(stored_a1(&path), "2");
    assert_save_refused(&mut app, "changed file");
}

#[gpui_kit::test]
fn saving_a_csv_over_the_preview_is_refused(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("book.csv");
    std::fs::write(&path, "2,6\n").unwrap();
    let mut app = Harness::open(cx, tripled());
    solve_b1_to_twelve(&mut app);
    let target = path.clone();
    app.update_in_window(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        let mut binding = CsvBinding::unresolved();
        // With nothing left to ask, only the preview stops this save.
        binding.accepted.formulas = true;
        workspace.save_csv(id, target, binding, ChangedFile::Replace, window, cx);
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "2,6\n");
    assert_save_refused(&mut app, "csv");
}

fn autosave_after_a_pause(app: &mut Harness<'_>, recovery_directory: &Path) -> PathBuf {
    let copy = app.update_in(|workspace, window, cx| {
        workspace.recovery_dir = Some(recovery_directory.to_path_buf());
        let id = workspace.documents.active_id().unwrap();
        workspace
            .documents
            .get_mut(id)
            .unwrap()
            .pause_editing_in_test();
        workspace.autosave(id, Duration::ZERO, window, cx);
        recovery::document_file(recovery_directory, id)
    });
    app.settle();
    copy
}

#[gpui_kit::test]
fn an_autosave_writes_no_copy_of_the_preview(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let mut app = Harness::open(cx, tripled());
    solve_b1_to_twelve(&mut app);
    let copy = autosave_after_a_pause(&mut app, directory.path());
    assert!(!copy.exists(), "the solution is not the user's yet");
    app.dispatch(actions::KeepGoalSeek);
    autosave_after_a_pause(&mut app, directory.path());
    let stored: f64 = stored_a1(&copy).parse().unwrap();
    assert!((stored - 4.0).abs() < 1e-6, "the copy holds {stored}");
}

// A search over many cells that ends while the status dialog is open.
fn convert_c1_over_the_preview(app: &mut Harness<'_>) {
    solve_b1_to_twelve(app);
    app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        let c1 = Range::single(at("C1"));
        workspace.start_background_scan(ScanKind::Convert, id, SHEET, c1, window, cx);
    });
    app.settle();
    assert!(in_status(app));
    assert!(is_text(app, "C1"), "nothing is written over the preview");
}

fn is_text(app: &mut Harness<'_>, a1: &str) -> bool {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).number.is_none())
}

fn with_a_number_as_text() -> Workbook {
    let mut book = tripled();
    book.set_input(SHEET, at("C1"), "'5").unwrap();
    book
}

#[gpui_kit::test]
fn numbers_found_over_the_preview_are_converted_after_cancel(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, with_a_number_as_text());
    convert_c1_over_the_preview(&mut app);
    app.dispatch(actions::CloseGoalSeek);
    app.advance(SAVE_AGAIN_POLL * 2);
    assert!(!is_text(&mut app, "C1"));
    assert_eq!(app.input("A1"), "2");
    app.undo();
    assert!(is_text(&mut app, "C1"));
    assert_eq!(app.input("A1"), "2");
}

#[gpui_kit::test]
fn numbers_found_over_the_preview_are_converted_after_ok(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, with_a_number_as_text());
    convert_c1_over_the_preview(&mut app);
    app.dispatch(actions::KeepGoalSeek);
    app.advance(SAVE_AGAIN_POLL * 2);
    assert!(!is_text(&mut app, "C1"));
    assert!(solved(&mut app));
}
