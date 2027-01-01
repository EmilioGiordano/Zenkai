use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::{Context, TestAppContext};
use zenkai_agent::protected_view::FileOrigin;
use zenkai_engine::{Engine, HighlightRule, Preset, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

use super::harness::Harness;
use super::workbooks::{LinkLoad, Opened};
use super::{Severity, Workspace};
use crate::actions::Redo;
use crate::documents::{Intent, Provenance};
use crate::files::FileLoad;

const RULE_CELLS: &str = "A1:A300";
// Room for what the rule gives to a few of its cells and not to all of them, as each takes some
// hundreds of bytes.
const ROOM: u64 = 30_000;

// A rule that formats the cells of A1:A300 above zero, where the first `filled` are.
fn book(filled: usize) -> Workbook {
    let sheet = SheetId(0);
    let mut book = Workbook::new_empty().unwrap();
    book.limit_rule_results(ROOM);
    let inputs = vec![vec!["1".to_string()]; filled];
    book.set_inputs(sheet, CellPos::default(), &inputs).unwrap();
    let cells = [Range::parse_a1(RULE_CELLS).unwrap()];
    let rule = HighlightRule::GreaterThan("0".to_string());
    book.add_highlight_rule(sheet, &cells, &rule, Preset::LightRedFill, || false)
        .unwrap();
    book
}

// Opens the workbook and then does `then` in the same step, as every way of opening one does.
fn open(
    app: &mut Harness<'_>,
    book: Workbook,
    then: impl FnOnce(&mut Workspace, &mut Context<Workspace>),
) -> WorkbookId {
    let id = app.update_in(|workspace, window, cx| {
        let id = workspace.open_document(book, None, Vec::new(), window, cx);
        then(workspace, cx);
        id
    });
    app.settle();
    id
}

fn show(app: &mut Harness<'_>, id: WorkbookId) {
    app.update_in(|workspace, window, cx| workspace.switch_to(id, window, cx));
    app.settle();
}

fn card(app: &mut Harness<'_>) -> Option<String> {
    app.update(|workspace, _| Some(workspace.notices.card()?.text.to_string()))
}

fn times_told(app: &mut Harness<'_>) -> usize {
    let told = t!("notice.rules_left_out");
    let notices = app.notice_texts();
    notices.iter().filter(|text| text.contains(told)).count()
}

#[gpui_kit::test]
fn opening_tells_once_that_some_rules_are_not_shown(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(300), |workspace, cx| {
        workspace.announce_opened(None, Opened::Requested, cx);
    });
    let told = t!("notice.rules_left_out");
    assert_eq!(card(&mut app).as_deref(), Some(told));
    assert_eq!(app.notice_severity(told), Some(Severity::Warning));
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 1);
}

#[gpui_kit::test]
fn a_workbook_whose_rules_are_all_shown_has_no_such_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(3), |workspace, cx| {
        workspace.announce_opened(None, Opened::Requested, cx);
    });
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 0);
}

// There is one card, so the warning of the file and the one of the rules share it.
#[gpui_kit::test]
fn the_warning_of_the_file_stays_beside_the_one_of_the_rules(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let rules = t!("notice.rules_left_out");
    open(&mut app, book(300), |workspace, cx| {
        workspace.documents.active_mut().unwrap().read_only = true;
        workspace.announce_opened(None, Opened::Requested, cx);
    });
    let both = format!("{} {rules}", t!("notice.opened_read_only"));
    assert_eq!(card(&mut app), Some(both));

    open(&mut app, book(300), |workspace, cx| {
        workspace.announce_loaded("book.xlsx", Provenance::Recovery, false, false, None, cx);
    });
    let both = format!("{} {rules}", t!("notice.recovered", name = "book.xlsx"));
    assert_eq!(card(&mut app), Some(both));
}

// As an agent opens one, and as the work of a lost session comes back.
#[gpui_kit::test]
fn a_workbook_opened_without_other_notices_tells_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(300), |_, _| {});
    let told = t!("notice.rules_left_out");
    assert_eq!(card(&mut app).as_deref(), Some(told));

    open(&mut app, book(300), |workspace, cx| {
        workspace.notify(Severity::Warning, t!("notice.recovered_work"), cx);
    });
    let both = format!("{} {told}", t!("notice.recovered_work"));
    assert_eq!(card(&mut app), Some(both));
}

#[gpui_kit::test]
fn a_workbook_off_screen_tells_it_once_it_is_shown(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book(3));
    // A blank workbook gives its place to the next one.
    app.select("C1");
    app.commit_to_selection("1");
    let first = app.update(|workspace, _| workspace.documents.shown_id().unwrap());
    open(&mut app, Workbook::new_empty().unwrap(), |_, _| {});
    app.update(|workspace, cx| {
        let document = workspace.documents.get_mut(first).unwrap();
        let inputs = vec![vec!["1".to_string()]; 300];
        let mut book = document.workbook_mut().unwrap();
        book.set_inputs(SheetId(0), CellPos::default(), &inputs)
            .unwrap();
        drop(book);
        workspace.follow_rules_left_out(first, true, cx);
        // Of something else, so the one of the rules does not go on with it.
        workspace.notify(Severity::Warning, "Older", cx);
    });
    assert_eq!(times_told(&mut app), 0);
    show(&mut app, first);
    let told = t!("notice.rules_left_out");
    assert_eq!(card(&mut app).as_deref(), Some(told));
    let second = open(&mut app, Workbook::new_empty().unwrap(), |_, _| {});
    assert_eq!(card(&mut app), None);
    show(&mut app, first);
    show(&mut app, second);
    assert_eq!(times_told(&mut app), 1);
}

// The warning it was added to is not of a workbook, so that one stays.
#[gpui_kit::test]
fn a_warning_that_stays_loses_what_was_said_of_the_rules_once_another_tab_is_shown(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let (warning, rules) = (t!("notice.recovered_work"), t!("notice.rules_left_out"));
    let both = format!("{warning} {rules}");
    let warn = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
        workspace.notify(Severity::Warning, warning, cx);
    };
    open(&mut app, book(300), warn);
    assert_eq!(card(&mut app).as_deref(), Some(both.as_str()));
    open(&mut app, Workbook::new_empty().unwrap(), |_, _| {});
    assert_eq!(card(&mut app).as_deref(), Some(warning));

    open(&mut app, book(300), warn);
    assert_eq!(card(&mut app).as_deref(), Some(both.as_str()));
    app.update_in(|workspace, window, cx| workspace.show_whats_new(window, cx));
    app.settle();
    assert_eq!(card(&mut app).as_deref(), Some(warning));
}

// Less memory was left for its rules than before it rested.
#[gpui_kit::test]
fn a_workbook_that_comes_back_from_rest_with_fewer_rules_tells_it(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(300), |workspace, cx| {
        workspace.announce_opened(None, Opened::Woken, cx);
    });
    assert_eq!(times_told(&mut app), 1);
}

#[gpui_kit::test]
fn a_workbook_that_comes_back_from_rest_does_not_tell_it_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(300), |workspace, cx| {
        let document = workspace.documents.active_mut().unwrap();
        document.rules_left_out_told = true;
        workspace.announce_opened(None, Opened::Woken, cx);
    });
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 0);
}

// The workbook left memory and its file is read again, as when its tab is shown.
fn read_again(app: &mut Harness<'_>, id: WorkbookId, file_changed: bool) {
    app.update_in(|workspace, window, cx| {
        assert!(workspace.documents.unload(id));
        workspace.documents.want(id, Intent::Switch);
        assert!(workspace.documents.start_loading(id).is_some());
        let file = FileLoad {
            workbook: book(300),
            unsupported: Vec::new(),
            read_only: false,
            origin: FileOrigin::Local,
            reader_fallback: None,
            csv: None,
        };
        let load = LinkLoad::Loaded {
            file: Box::new(file),
            provenance: Provenance::File,
            copy: None,
            recovery_lost: false,
            dump_lost: false,
            file_changed,
            spent_dump: None,
        };
        workspace.finish_load(id, load, Instant::now(), window, cx);
    });
    app.settle();
}

#[gpui_kit::test]
fn a_file_that_another_program_changed_tells_it_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    // A blank workbook gives its place to the next one.
    app.select("C1");
    app.commit_to_selection("1");
    let other = app.update(|workspace, _| workspace.documents.shown_id().unwrap());
    let id = app.update_in(|workspace, window, cx| {
        let path = PathBuf::from("rules.xlsx");
        workspace.open_document(book(300), Some(path), Vec::new(), window, cx)
    });
    app.settle();
    assert_eq!(times_told(&mut app), 1);
    for (file_changed, times) in [(false, 1), (true, 2)] {
        show(&mut app, other);
        read_again(&mut app, id, file_changed);
        let shown = app.update(|workspace, _| workspace.documents.shown_id());
        assert_eq!(shown, Some(id));
        assert_eq!(times_told(&mut app), times);
    }
}

#[gpui_kit::test]
fn an_edit_that_leaves_rules_out_tells_it_until_they_are_shown_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, book(1));
    app.select("A2");
    app.commit_to_selection("1");
    assert_eq!(times_told(&mut app), 0);

    app.select(RULE_CELLS);
    app.commit_to_selection("1");
    let told = t!("notice.rules_left_out");
    assert_eq!(card(&mut app).as_deref(), Some(told));
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 1);

    app.undo();
    app.undo();
    assert_eq!(card(&mut app), None);
    app.dispatch(Redo);
    assert_eq!(card(&mut app).as_deref(), Some(told));
    assert_eq!(times_told(&mut app), 2);
}

#[gpui_kit::test]
fn rules_shown_again_take_back_only_their_part_of_the_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let id = open(&mut app, book(300), |workspace, cx| {
        workspace.documents.active_mut().unwrap().read_only = true;
        workspace.announce_opened(None, Opened::Requested, cx);
    });
    let other = WorkbookId(id.0 + 1);
    let both = card(&mut app);
    app.update(|workspace, cx| workspace.follow_rules_left_out(other, false, cx));
    assert_eq!(card(&mut app), both);
    app.update(|workspace, cx| workspace.follow_rules_left_out(id, false, cx));
    let read_only = t!("notice.opened_read_only");
    assert_eq!(card(&mut app).as_deref(), Some(read_only));
}
