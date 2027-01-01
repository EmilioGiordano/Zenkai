use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, HighlightRule, Preset, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::Severity;
use super::harness::Harness;
use super::workbooks::Opened;
use crate::actions::Redo;
use crate::documents::Provenance;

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

fn open(app: &mut Harness<'_>, book: Workbook, read_only: bool) {
    app.update_in(|workspace, window, cx| {
        workspace.open_document(book, None, Vec::new(), window, cx);
        workspace.documents.active_mut().unwrap().read_only = read_only;
    });
}

fn announce(app: &mut Harness<'_>, opened: Opened) {
    app.update(|workspace, cx| workspace.announce_opened(None, opened, cx));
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
    open(&mut app, book(300), false);
    announce(&mut app, Opened::Requested);
    let told = t!("notice.rules_left_out");
    assert_eq!(card(&mut app).as_deref(), Some(told));
    assert_eq!(app.notice_severity(told), Some(Severity::Warning));
    announce(&mut app, Opened::Lazy);
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 1);
}

#[gpui_kit::test]
fn a_workbook_whose_rules_are_all_shown_has_no_such_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(3), false);
    announce(&mut app, Opened::Requested);
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 0);
}

// There is one card, so the warning of the file and the one of the rules share it.
#[gpui_kit::test]
fn the_warning_of_the_file_stays_beside_the_one_of_the_rules(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let rules = t!("notice.rules_left_out");
    open(&mut app, book(300), true);
    announce(&mut app, Opened::Requested);
    let both = format!("{} {rules}", t!("notice.opened_read_only"));
    assert_eq!(card(&mut app), Some(both));

    open(&mut app, book(300), false);
    app.update(|workspace, cx| {
        workspace.announce_loaded("book.xlsx", Provenance::Recovery, false, false, None, cx);
    });
    let both = format!("{} {rules}", t!("notice.recovered", name = "book.xlsx"));
    assert_eq!(card(&mut app), Some(both));
}

#[gpui_kit::test]
fn a_workbook_that_comes_back_from_rest_does_not_tell_it_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    open(&mut app, book(300), false);
    announce(&mut app, Opened::Woken);
    app.select("C1");
    app.commit_to_selection("2");
    assert_eq!(times_told(&mut app), 0);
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
