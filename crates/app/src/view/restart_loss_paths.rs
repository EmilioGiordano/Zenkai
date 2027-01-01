// Spec: after a restart with unsaved work, Save asks only about what the recovery copy really
// lacks of the file, as it would have before the restart.
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{Chart, ChartType, Workbook as Source};
use zenkai_engine::{Engine, Unsupported, Workbook, open_xlsx};
use zenkai_i18n::t;
use zenkai_types::{CellPos, RowIdx, SheetId};

use super::harness::Harness;
use super::lifecycle::Lifecycle;
use crate::actions;
use crate::close_prompt::ClosePlan;
use crate::session::{Loaded, Session};

const PAGE: &str = "https://example.com/plan";

struct Desk {
    directory: tempfile::TempDir,
}

impl Desk {
    // A file that says "old", with a chart on its second sheet and, on the first, a link to a
    // cell of the third and one to a page.
    fn new() -> Desk {
        let desk = Desk {
            directory: tempfile::tempdir().unwrap(),
        };
        let mut source = Source::new();
        let sheet = source.add_worksheet();
        sheet.write_string(0, 0, "old").unwrap();
        sheet.write_url(1, 0, PAGE).unwrap();
        sheet.write_url(2, 0, "internal:Sheet3!A5").unwrap();
        let mut chart = Chart::new(ChartType::Line);
        chart.add_series().set_values("Sheet1!$B$1:$B$3");
        source.add_worksheet().insert_chart(2, 2, &chart).unwrap();
        source.add_worksheet().write_number(4, 0, 5.0).unwrap();
        source.save(desk.file()).unwrap();
        std::fs::create_dir(desk.recovery()).unwrap();
        desk.assert_file("old");
        desk
    }

    fn file(&self) -> PathBuf {
        self.directory.path().join("book.xlsx")
    }

    fn recovery(&self) -> PathBuf {
        self.directory.path().join("recovery")
    }

    fn open<'a>(&self, cx: &'a mut TestAppContext) -> Harness<'a> {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        let (file, recovery) = (self.file(), self.recovery());
        app.update_in_window(|workspace, window, cx| {
            workspace.recovery_dir = Some(recovery);
            workspace.open_path(file, window, cx);
        });
        app.settle();
        assert_eq!(app.input("A1"), "old");
        app
    }

    fn leave(&self, app: &mut Harness<'_>, copy: &str) -> Session {
        app.update_in(|workspace, window, cx| {
            let id = workspace.documents.active_id().unwrap();
            let document = workspace.documents.get_mut(id).unwrap();
            document.pause_editing_in_test();
            workspace.autosave(id, Duration::ZERO, window, cx);
        });
        app.settle();
        self.recorded(app, copy)
    }

    // The closed app stays in the test, so it can still be asked for the session it wrote.
    fn close(&self, app: &mut Harness<'_>, copy: &str) -> Session {
        app.update_in(|workspace, window, cx| {
            workspace.run_close(ClosePlan::default(), window, cx);
        });
        app.settle();
        app.update(|workspace, _| workspace.lifecycle = Lifecycle::Running);
        self.recorded(app, copy)
    }

    // The session as the next start reads it. The copy gets the name that another process gives
    // it, as the next start never has the same one.
    fn recorded(&self, app: &mut Harness<'_>, copy: &str) -> Session {
        let session = app.update(|workspace, cx| {
            workspace.persist_session(cx);
            workspace.saved_session.clone().unwrap()
        });
        let mut session: Session =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        let record = session
            .spaces
            .iter_mut()
            .flat_map(|space| &mut space.files)
            .find(|file| file.path.is_some())
            .unwrap();
        let written = record.recovery.replace(copy.to_string()).unwrap();
        std::fs::rename(self.recovery().join(written), self.recovery().join(copy)).unwrap();
        session
    }

    fn start<'a>(&self, session: Session, a1: &str, cx: &'a mut TestAppContext) -> Harness<'a> {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        let recovery = self.recovery();
        app.update_in_window(|workspace, window, cx| {
            workspace.recovery_dir = Some(recovery);
            workspace.apply_session(
                Loaded::Restored(session),
                true,
                Vec::new(),
                None,
                window,
                cx,
            );
        });
        app.settle();
        assert_eq!(app.input("A1"), a1);
        app
    }

    fn part(&self, name: &str) -> String {
        let file = std::fs::File::open(self.file()).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut text = String::new();
        let mut part = archive.by_name(name).unwrap();
        part.read_to_string(&mut text).unwrap();
        text
    }

    // The file says `a1` and still has its chart and both links.
    fn assert_file(&self, a1: &str) {
        let book = open_xlsx(&self.file()).unwrap().workbook;
        assert_eq!(book.cell(SheetId(0), CellPos::default()).text, a1);
        assert!(self.part("xl/charts/chart1.xml").contains("chart"));
        assert!(
            self.part("xl/worksheets/_rels/sheet1.xml.rels")
                .contains(PAGE)
        );
        assert!(self.part("xl/worksheets/sheet1.xml").contains("Sheet3!A5"));
    }

    fn assert_save_asks(&self, app: &mut Harness<'_>) {
        app.dispatch(actions::Save);
        app.answer_prompt(t!("button.cancel"));
        self.assert_file("old");
    }
}

fn type_in_a1(app: &mut Harness<'_>, text: &str) {
    app.select("A1");
    app.type_text(text);
    app.press("enter");
    assert_eq!(app.input("A1"), text);
}

fn change_book(app: &mut Harness<'_>, change: impl FnOnce(&mut Workbook)) {
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        change(&mut document.workbook_mut().unwrap());
    });
}

// Zenkai cannot move what names the cells of another sheet, so a row inserted over the target of
// a link drops the links and the chart.
fn lose_links_and_chart(app: &mut Harness<'_>) {
    change_book(app, |book| {
        book.insert_rows(SheetId(2), RowIdx::clamped(1), 1).unwrap();
    });
}

#[gpui_kit::test]
fn save_after_a_restart_writes_the_file_when_its_copy_lacks_nothing(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    app.dispatch(actions::Save);

    desk.assert_file("mine");
}

#[gpui_kit::test]
fn save_after_a_restart_still_asks_when_its_copy_lost_the_links_and_the_chart(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    lose_links_and_chart(&mut app);
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    desk.assert_save_asks(&mut app);
    app.dispatch(actions::SaveAs);
    app.choose_new_path(&desk.file());
    app.answer_prompt(t!("button.cancel"));
    desk.assert_file("old");
}

#[gpui_kit::test]
fn a_normal_close_records_that_its_copy_lacks_nothing(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    type_in_a1(&mut app, "mine");
    let session = desk.close(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    app.dispatch(actions::Save);

    desk.assert_file("mine");
}

// The copy cannot hold a typed #SPILL!, and still has the links and the chart.
#[gpui_kit::test]
fn a_normal_close_records_what_its_copy_lacks(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    change_book(&mut app, |book| {
        let cell = CellPos::parse_a1("B1").unwrap();
        book.set_input(SheetId(0), cell, "#SPILL!").unwrap();
    });
    type_in_a1(&mut app, "mine");
    let session = desk.close(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        assert!(document.unsupported.contains(&Unsupported::Charts));
        assert_eq!(document.unseen_losses(), [Unsupported::ErrorValues]);
    });
    desk.assert_save_asks(&mut app);
}

#[gpui_kit::test]
fn save_as_onto_the_file_after_a_restart_writes_it_when_its_copy_lacks_nothing(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    app.dispatch(actions::SaveAs);
    app.choose_new_path(&desk.file());

    desk.assert_file("mine");
}

#[gpui_kit::test]
fn save_after_a_restart_asks_about_a_file_put_back_with_an_older_time(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");
    let file = std::fs::File::options()
        .write(true)
        .open(desk.file())
        .unwrap();
    let older = file.metadata().unwrap().modified().unwrap() - Duration::from_secs(3600);
    file.set_modified(older).unwrap();
    drop(file);

    let mut app = desk.start(session, "mine", after);
    desk.assert_save_asks(&mut app);
}

#[gpui_kit::test]
fn save_after_a_restart_asks_when_the_session_does_not_know_the_time_of_the_file(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    type_in_a1(&mut app, "mine");
    let mut session = desk.leave(&mut app, "autosave-1-1-7.xlsx");
    for file in session.spaces.iter_mut().flat_map(|space| &mut space.files) {
        file.file_modified = None;
    }

    let mut app = desk.start(session, "mine", after);
    desk.assert_save_asks(&mut app);
}

#[gpui_kit::test]
fn what_a_copy_lacks_is_asked_about_after_a_second_restart_too(
    first: &mut TestAppContext,
    second: &mut TestAppContext,
    third: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(first);
    lose_links_and_chart(&mut app);
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", second);
    type_in_a1(&mut app, "later");
    let session = desk.leave(&mut app, "autosave-2-1-7.xlsx");

    let mut app = desk.start(session, "later", third);
    desk.assert_save_asks(&mut app);
}

// The crash came before the session heard of the last copy, so its list is of an older one.
#[gpui_kit::test]
fn a_copy_newer_than_the_session_is_asked_about(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    type_in_a1(&mut app, "first");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");
    lose_links_and_chart(&mut app);
    type_in_a1(&mut app, "mine");
    desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    desk.assert_save_asks(&mut app);
}

// The first copy lacks the links and the chart and the last one, the only one left, has them.
#[gpui_kit::test]
fn a_loss_that_was_undone_before_the_restart_is_not_asked_about(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    lose_links_and_chart(&mut app);
    type_in_a1(&mut app, "without");
    desk.leave(&mut app, "autosave-1-1-6.xlsx");
    app.dispatch(actions::Undo);
    change_book(&mut app, |book| book.undo().unwrap());
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    app.dispatch(actions::Save);

    desk.assert_file("mine");
}

// Deleting a sheet takes its chart out on purpose, so Save never asks about it.
#[gpui_kit::test]
fn a_sheet_deleted_with_its_chart_before_the_restart_is_not_asked_about(
    before: &mut TestAppContext,
    after: &mut TestAppContext,
) {
    let desk = Desk::new();
    let mut app = desk.open(before);
    change_book(&mut app, |book| book.delete_sheet(SheetId(1)).unwrap());
    type_in_a1(&mut app, "mine");
    let session = desk.leave(&mut app, "autosave-1-1-7.xlsx");

    let mut app = desk.start(session, "mine", after);
    app.dispatch(actions::Save);

    let saved = open_xlsx(&desk.file()).unwrap().workbook;
    assert_eq!(saved.cell(SheetId(0), CellPos::default()).text, "mine");
    assert_eq!(saved.sheets().len(), 2);
}
