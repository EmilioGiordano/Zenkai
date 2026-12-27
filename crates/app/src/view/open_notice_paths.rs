use gpui_kit::TestAppContext;
use zenkai_engine::{Unsupported, Workbook};
use zenkai_i18n::t;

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

// The warnings a load from `provenance` shows for a workbook with tables, read-only or not.
fn warned_after_a_load(cx: &mut TestAppContext, provenance: Provenance, read_only: bool) -> bool {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| {
        let id = workspace.open_document(
            Workbook::new_empty().unwrap(),
            None,
            vec![Unsupported::Tables],
            window,
            cx,
        );
        workspace.documents.get_mut(id).unwrap().read_only = read_only;
        workspace.announce_loaded("book.xlsx", provenance, false, false, None, cx);
    });
    app.update(|workspace, _| workspace.notices.card().is_some())
}

#[gpui_kit::test]
fn a_workbook_that_wakes_from_rest_does_not_warn_again(cx: &mut TestAppContext) {
    assert!(!warned_after_a_load(cx, Provenance::Dump, false));
}

#[gpui_kit::test]
fn a_read_only_workbook_that_wakes_from_rest_does_not_warn_again(cx: &mut TestAppContext) {
    assert!(!warned_after_a_load(cx, Provenance::Dump, true));
}

#[gpui_kit::test]
fn a_workbook_of_the_last_session_warns_when_its_tab_loads(cx: &mut TestAppContext) {
    assert!(warned_after_a_load(cx, Provenance::File, false));
}
