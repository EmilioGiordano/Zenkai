use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range};

use super::harness::Harness;
use crate::actions;

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn open() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(zenkai_types::SheetId(0), CellPos::default(), "1")
        .unwrap();
    book
}

fn submit(app: &mut Harness<'_>, text: &str) {
    app.dispatch(actions::GoTo);
    app.type_text(text);
    app.press("enter");
}

fn areas(app: &mut Harness<'_>) -> Vec<Range> {
    app.update(|workspace, cx| workspace.selected_areas(cx))
}

#[gpui_kit::test]
fn two_areas_separated_by_a_comma_are_both_selected(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, open());
    submit(&mut app, "C3,E5:F6");
    assert_eq!(areas(&mut app), [range("C3"), range("E5:F6")]);
}

#[gpui_kit::test]
fn a_part_that_is_not_a_reference_is_reported_and_nothing_is_selected(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, open());
    submit(&mut app, "C3,1abc");
    assert_eq!(areas(&mut app), [range("A1")]);
    let refused = t!("notice.not_a_reference", target = "C3,1abc");
    assert!(app.notice_texts().contains(&refused.to_string()));
}

#[gpui_kit::test]
fn whole_columns_in_a_comma_list_are_all_selected(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, open());
    submit(&mut app, "B:B,D:D");
    assert_eq!(
        areas(&mut app),
        [range("B1:B1048576"), range("D1:D1048576")]
    );
}
