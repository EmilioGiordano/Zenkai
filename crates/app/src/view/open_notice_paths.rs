use gpui_kit::TestAppContext;
use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{Unsupported, Workbook};
use zenkai_i18n::t;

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
