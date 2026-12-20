use gpui_kit::TestAppContext;
use zenkai_engine::{Unsupported, Workbook};
use zenkai_i18n::t;

use super::Severity;
use super::harness::Harness;
use super::workbooks::Opened;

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
