// Spec: a workbook that comes back from its recovery copy keeps the charts and links that copy
// holds in every later save, also after autosaves have replaced the copy.
use std::io::Read;
use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{Chart, ChartType, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_i18n::t;
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::document::{self, FileJob};
use crate::recovery;
use crate::session::{FileRecord, Loaded, Session, SpaceRecord, ViewRecord};

const COPY: &str = "autosave-1-1-7.xlsx";
const CHART: &str = "xl/charts/chart1.xml";
const LINK: &str = "https://example.com/plan";
const PLOTS: SheetId = SheetId(1);

struct Crashed {
    directory: tempfile::TempDir,
}

impl Crashed {
    // The user's file says "old" and the copy a dead session left says "mine". Both hold a link
    // on the first sheet and a chart on the second.
    fn new() -> Crashed {
        let crashed = Crashed {
            directory: tempfile::tempdir().unwrap(),
        };
        let mut source = Source::new();
        let sheet = source.add_worksheet();
        sheet.write_string(0, 0, "old").unwrap();
        sheet.write_url(1, 0, LINK).unwrap();
        let mut chart = Chart::new(ChartType::Line);
        chart.add_series().set_values("Sheet1!$B$1:$B$3");
        source.add_worksheet().insert_chart(2, 2, &chart).unwrap();
        source.save(crashed.file()).unwrap();
        std::fs::create_dir(crashed.recovery()).unwrap();
        let mut book = open_xlsx(&crashed.file()).unwrap().workbook;
        book.set_input(SheetId(0), CellPos::default(), "mine")
            .unwrap();
        let copy = crashed.recovery().join(COPY);
        save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
        assert_holds_everything(&copy, "mine");
        crashed
    }

    fn file(&self) -> PathBuf {
        self.directory.path().join("book.xlsx")
    }

    fn recovery(&self) -> PathBuf {
        self.directory.path().join("recovery")
    }

    fn session(&self, listed: &[&str]) -> Session {
        let modified = std::fs::metadata(self.file()).unwrap().modified().unwrap();
        Session::new(
            true,
            vec![SpaceRecord {
                name: "Work".to_string(),
                collapsed: false,
                color: Default::default(),
                appearance: Default::default(),
                files: vec![FileRecord {
                    path: Some(self.file().to_string_lossy().into_owned()),
                    recovery: Some(COPY.to_string()),
                    untitled: 0,
                    dirty: true,
                    read_only: false,
                    kind: Default::default(),
                    mode: Default::default(),
                    csv: None,
                    base: None,
                    file_modified: Some(modified),
                    pdf: Default::default(),
                    text_zoom: Default::default(),
                    unsupported: listed.iter().map(|kind| kind.to_string()).collect(),
                    copy_lacks: None,
                    active: true,
                    sheet: 0,
                    view: ViewRecord {
                        active_row: 0,
                        active_col: 0,
                        corner_row: 0,
                        corner_col: 0,
                        top: 0,
                        left: 0,
                    },
                }],
            }],
        )
    }

    // The session file lists the workbook, so it comes back with its file.
    fn reopened<'a>(&self, cx: &'a mut TestAppContext) -> Harness<'a> {
        self.reopened_listing(&[], cx)
    }

    // `listed` is what the session says the file holds that Zenkai does not show.
    fn reopened_listing<'a>(&self, listed: &[&str], cx: &'a mut TestAppContext) -> Harness<'a> {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        let (session, recovery) = (self.session(listed), self.recovery());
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
        assert_eq!(app.input("A1"), "mine");
        app
    }

    // Nothing lists the copy, so the app offers it.
    fn recovered<'a>(&self, cx: &'a mut TestAppContext) -> Harness<'a> {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        let recovery = self.recovery();
        app.update_in_window(|workspace, window, cx| {
            let copies = vec![recovery.join(COPY)];
            workspace.recovery_dir = Some(recovery);
            workspace.apply_session(Loaded::Absent, true, copies, None, window, cx);
        });
        app.answer_prompt(t!("recovery.open"));
        assert_eq!(app.input("A1"), "mine");
        app
    }
}

fn part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

fn assert_holds_everything(path: &Path, a1: &str) {
    let book = open_xlsx(path).unwrap().workbook;
    assert_eq!(book.cell(SheetId(0), CellPos::default()).text, a1);
    assert!(part(path, CHART).is_some(), "the chart is gone");
    let links = part(path, "xl/worksheets/_rels/sheet1.xml.rels").unwrap_or_default();
    assert!(links.contains(LINK), "the link is gone: {links}");
}

fn type_in_a1(app: &mut Harness<'_>, text: &str) {
    app.select("A1");
    app.type_text(text);
    app.press("enter");
    assert_eq!(app.input("A1"), text);
}

// Writes the copy as the autosave does, and answers where it is and what it lacks.
fn autosave(app: &mut Harness<'_>, crashed: &Crashed) -> (PathBuf, Vec<Unsupported>) {
    let (shared, id) = app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        (document.shared_workbook(), document.id)
    });
    let target = recovery::document_file(&crashed.recovery(), id);
    let lacks = document::write_snapshot(
        &shared,
        FileJob::Autosaving,
        &target,
        SaveTarget::Copy,
        recovery::write,
    )
    .unwrap();
    (target, lacks)
}

#[gpui_kit::test]
fn a_workbook_of_the_last_session_saves_its_chart_and_link(cx: &mut TestAppContext) {
    let crashed = Crashed::new();
    let mut app = crashed.reopened(cx);
    app.dispatch(actions::Save);
    assert_holds_everything(&crashed.file(), "mine");
}

// A session of an older version does not say what the copy lacks, so Save asks for another name.
#[gpui_kit::test]
fn a_workbook_saved_under_the_name_it_asks_for_keeps_its_chart_and_link(cx: &mut TestAppContext) {
    let crashed = Crashed::new();
    let mut app = crashed.reopened_listing(&["charts"], cx);
    let target = crashed.directory.path().join("other.xlsx");
    app.dispatch(actions::Save);
    app.answer_prompt(t!("button.save_as"));
    app.choose_new_path(&target);
    assert_holds_everything(&target, "mine");
    assert_holds_everything(&crashed.file(), "old");
}

#[gpui_kit::test]
fn a_recovered_workbook_saves_its_chart_and_link(cx: &mut TestAppContext) {
    let crashed = Crashed::new();
    let mut app = crashed.recovered(cx);
    let target = crashed.directory.path().join("saved.xlsx");
    app.dispatch(actions::SaveAs);
    app.choose_new_path(&target);
    assert_holds_everything(&target, "mine");
}

#[gpui_kit::test]
fn autosaves_after_a_restart_keep_the_chart_and_the_link(cx: &mut TestAppContext) {
    let crashed = Crashed::new();
    let mut app = crashed.reopened(cx);
    for text in ["first", "second"] {
        type_in_a1(&mut app, text);
        let (copy, lacks) = autosave(&mut app, &crashed);
        assert_eq!(lacks, [], "{text}");
        assert_holds_everything(&copy, text);
    }
    app.dispatch(actions::Save);
    assert_holds_everything(&crashed.file(), "second");
}

// The autosave in between writes a copy without the sheet, and must not be the only file left
// that held its chart.
#[gpui_kit::test]
fn a_sheet_deleted_and_brought_back_around_an_autosave_keeps_its_chart(cx: &mut TestAppContext) {
    let crashed = Crashed::new();
    let mut app = crashed.reopened(cx);
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        document
            .workbook_mut()
            .unwrap()
            .delete_sheet(PLOTS)
            .unwrap();
    });
    let (copy, _) = autosave(&mut app, &crashed);
    assert_eq!(part(&copy, CHART), None);
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        document.workbook_mut().unwrap().undo().unwrap();
    });
    app.dispatch(actions::Save);
    assert_holds_everything(&crashed.file(), "mine");
}
