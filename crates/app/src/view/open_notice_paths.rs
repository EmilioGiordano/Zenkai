use std::path::Path;

use gpui_kit::TestAppContext;
use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{Unsupported, Workbook};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::Severity;
use super::harness::Harness;
use super::workbooks::Opened;
use crate::documents::Provenance;

#[derive(Clone, Copy, Debug)]
enum File {
    WithTables,
    ReadOnly,
    FromInternet,
}

impl File {
    fn warning(self) -> &'static str {
        match self {
            File::WithTables => t!("unsupported.tables"),
            File::ReadOnly => t!("notice.opened_read_only"),
            File::FromInternet => t!("notice.protected_view"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Asked,
    // As a tab of the last session does when it is first shown.
    Lazily,
}

fn open(app: &mut Harness<'_>, file: File, way: Way) {
    app.update_in(|workspace, window, cx| {
        let unsupported = match file {
            File::WithTables => vec![Unsupported::Tables],
            File::ReadOnly | File::FromInternet => Vec::new(),
        };
        let book = Workbook::new_empty().unwrap();
        workspace.open_document(book, None, unsupported, window, cx);
        let document = workspace.documents.active_mut().unwrap();
        match file {
            File::WithTables => {}
            File::ReadOnly => document.read_only = true,
            File::FromInternet => document.origin = FileOrigin::Internet,
        }
        match way {
            Way::Asked => workspace.announce_opened(None, Opened::Requested, cx),
            Way::Lazily => {
                workspace.announce_loaded("book.xlsx", Provenance::File, false, false, None, cx);
            }
        }
    })
}

fn card(app: &mut Harness<'_>) -> Option<(Severity, String)> {
    app.update(|workspace, _| {
        let card = workspace.notices.card()?;
        Some((card.severity, card.text.to_string()))
    })
}

#[gpui_kit::test]
fn the_open_warning_of_one_workbook_is_gone_after_switching_to_another(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select("A1");
    app.commit_to_selection("1");
    let first = app.update(|workspace, _| workspace.documents.shown_id().unwrap());
    for (file, way) in [
        (File::WithTables, Way::Asked),
        (File::WithTables, Way::Lazily),
        (File::ReadOnly, Way::Asked),
        (File::ReadOnly, Way::Lazily),
        (File::FromInternet, Way::Asked),
    ] {
        open(&mut app, file, way);
        let (severity, text) = card(&mut app).expect("the open warning is up");
        assert_eq!(severity, Severity::Warning, "{file:?} {way:?}");
        assert!(text.contains(file.warning()), "{file:?} {way:?}: {text}");

        app.update_in(|workspace, window, cx| workspace.switch_to(first, window, cx));
        app.settle();
        assert_eq!(card(&mut app), None, "{file:?} {way:?}");
        assert!(app.update(|workspace, _| {
            let status = workspace.notices.status();
            status.is_none_or(|status| status.text != text)
        }));
    }
}

#[gpui_kit::test]
fn a_tab_of_the_last_session_from_the_internet_is_no_news(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, File::FromInternet, Way::Lazily);
    assert_eq!(card(&mut app), None);
}

fn write_file(path: &Path, with_chart: bool) {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 1.0).unwrap();
    if with_chart {
        let mut chart = rust_xlsxwriter::Chart::new(rust_xlsxwriter::ChartType::Line);
        chart.add_series().set_values("Sheet1!$A$1:$A$1");
        sheet.insert_chart(1, 1, &chart).unwrap();
    }
    source.save(path).unwrap();
}

// The file at `path` open in its tab, and another workbook on screen.
fn open_and_leave(app: &mut Harness<'_>, path: &Path, warned: bool) -> WorkbookId {
    app.update_in(|workspace, window, cx| workspace.open_path(path.to_path_buf(), window, cx));
    app.settle();
    let id = app.update(|workspace, _| workspace.documents.active_id().unwrap());
    assert_eq!(warns(app), warned);
    app.update_in(|workspace, window, cx| workspace.create_document(window, cx));
    app.settle();
    assert!(!warns(app));
    id
}

fn rest(app: &mut Harness<'_>, id: WorkbookId) {
    assert!(app.update(|workspace, _| workspace.documents.unload(id)));
}

fn come_back(app: &mut Harness<'_>, id: WorkbookId) {
    app.update_in(|workspace, window, cx| workspace.switch_to(id, window, cx));
    app.settle();
    let loaded = app.update(|workspace, _| workspace.documents.active_id() == Some(id));
    assert!(loaded, "the workbook is on screen again");
}

fn warns(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.notices.card().is_some())
}

fn tells_of_charts(app: &mut Harness<'_>) -> bool {
    let charts = t!("unsupported.charts");
    app.notice_texts().iter().any(|text| text.contains(charts))
}

#[gpui_kit::test]
fn a_workbook_that_comes_back_from_rest_does_not_warn_again(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("charted.xlsx");
    write_file(&path, true);
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let id = open_and_leave(&mut app, &path, true);
    rest(&mut app, id);
    come_back(&mut app, id);
    assert!(!warns(&mut app));
}

#[gpui_kit::test]
fn a_file_that_got_a_chart_while_its_workbook_rested_warns(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("plain.xlsx");
    write_file(&path, false);
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let id = open_and_leave(&mut app, &path, false);
    rest(&mut app, id);
    write_file(&path, true);
    come_back(&mut app, id);
    assert!(tells_of_charts(&mut app));
}

#[gpui_kit::test]
fn a_charted_file_that_changed_while_its_workbook_rested_warns_again(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("charted.xlsx");
    write_file(&path, true);
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let id = open_and_leave(&mut app, &path, true);
    rest(&mut app, id);
    write_file(&path, true);
    come_back(&mut app, id);
    let charts = t!("unsupported.charts");
    let told = app.notice_texts();
    assert_eq!(told.iter().filter(|text| text.contains(charts)).count(), 2);
}

#[gpui_kit::test]
fn a_read_only_workbook_warns_the_first_time_it_is_shown_and_no_more(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let shown = |app: &mut Harness<'_>, provenance: Provenance| {
        app.update(|workspace, cx| {
            workspace.notices.dismiss_card();
            workspace.announce_loaded("book.xls", provenance, false, false, None, cx);
        });
        warns(app)
    };
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().unwrap();
        workspace.documents.get_mut(id).unwrap().read_only = true;
    });
    // One that loaded while another was on screen has not told yet.
    assert!(shown(&mut app, Provenance::Dump));
    assert!(!shown(&mut app, Provenance::Dump));
    assert!(!shown(&mut app, Provenance::File));
}
