use std::path::Path;

use gpui_kit::TestAppContext;
use zenkai_engine::{Unsupported, Workbook};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::Severity;
use super::harness::Harness;
use super::workbooks::Opened;
use crate::documents::Provenance;

fn open_with_tables(app: &mut Harness<'_>) {
    app.update_in(|workspace, window, cx| {
        workspace.open_document(
            Workbook::new_empty().unwrap(),
            None,
            vec![Unsupported::Tables],
            window,
            cx,
        );
        workspace.announce_opened(None, Opened::Requested, cx);
    })
}

#[gpui_kit::test]
fn the_open_warning_of_one_workbook_is_gone_after_switching_to_another(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select("A1");
    app.commit_to_selection("1");
    let first = app.update(|workspace, _| workspace.documents.shown_id().unwrap());
    open_with_tables(&mut app);
    let warned = app.update(|workspace, _| {
        workspace
            .notices
            .card()
            .map(|card| (card.severity, card.text.to_string()))
    });
    let (severity, text) = warned.expect("the open warning is up");
    assert_eq!(severity, Severity::Warning);
    assert!(text.contains(t!("unsupported.tables")), "{text}");

    app.update_in(|workspace, window, cx| workspace.switch_to(first, window, cx));
    app.settle();
    assert!(app.update(|workspace, _| workspace.notices.card().is_none()));
    assert!(app.update(|workspace, _| {
        workspace
            .notices
            .status()
            .is_none_or(|status| status.text != text)
    }));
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
