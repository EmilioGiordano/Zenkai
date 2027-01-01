use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, StyleChange};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const LARGE_ROWS: u32 = 20_000;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// Each column puts the rows in another order, so a test tells which one was the key.
fn records() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "c"),
        ("B1", "10"),
        ("C1", "x2"),
        ("A2", "a"),
        ("B2", "30"),
        ("C2", "x3"),
        ("A3", "b"),
        ("B3", "20"),
        ("C3", "x1"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

const AS_TYPED: [&str; 3] = ["c 10 x2", "a 30 x3", "b 20 x1"];
const BY_A: [&str; 3] = ["a 30 x3", "b 20 x1", "c 10 x2"];
const BY_B: [&str; 3] = ["c 10 x2", "b 20 x1", "a 30 x3"];
const BY_C: [&str; 3] = ["b 20 x1", "c 10 x2", "a 30 x3"];
const ONLY_B: [&str; 3] = ["c 10 x2", "a 20 x3", "b 30 x1"];

fn rows(app: &mut Harness<'_>) -> Vec<String> {
    (1..=3)
        .map(|row| ["A", "B", "C"].map(|column| app.input(&format!("{column}{row}"))))
        .map(|cells| cells.join(" "))
        .collect()
}

fn selected(app: &mut Harness<'_>) -> Range {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().range())
}

fn active(app: &mut Harness<'_>) -> CellPos {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().active)
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn asks(app: &mut Harness<'_>) -> bool {
    let question = (
        t!("sort.warning.title").to_string(),
        t!("sort.warning.detail").to_string(),
    );
    match app.question() {
        Some(shown) => {
            assert_eq!(shown, question);
            true
        }
        None => false,
    }
}

// Past the question, which keeps the commands of the user out while it is open.
fn write_behind(app: &mut Harness<'_>, a1: &'static str) {
    app.update_in(|workspace, window, cx| {
        let id = workspace.documents.active_id().unwrap();
        workspace.edit_document(id, window, cx, move |book| {
            book.set_input(SHEET, at(a1), "written")
        })
    });
}

fn expanded(cx: &mut TestAppContext, selection: &str, whole: &str, sorted: [&str; 3]) {
    let mut app = Harness::open(cx, records());
    app.select(selection);
    let depth = undo_depth(&mut app);
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app), "{selection}");
    assert_eq!(rows(&mut app), AS_TYPED);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(rows(&mut app), sorted);
    assert_eq!(selected(&mut app), range(whole));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(rows(&mut app), AS_TYPED);
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn expanding_to_both_sides_keeps_the_rows_whole_and_one_undo_brings_them_back(
    cx: &mut TestAppContext,
) {
    expanded(cx, "B1:B3", "A1:C3", BY_B);
}

#[gpui_kit::test]
fn expanding_to_the_right_takes_every_column_up_to_a_blank_one(cx: &mut TestAppContext) {
    expanded(cx, "A1:A3", "A1:C3", BY_A);
}

#[gpui_kit::test]
fn expanding_to_the_left_takes_every_column_up_to_the_edge(cx: &mut TestAppContext) {
    expanded(cx, "C1:C3", "A1:C3", BY_C);
}

#[gpui_kit::test]
fn a_selection_of_two_columns_expands_to_the_third(cx: &mut TestAppContext) {
    expanded(cx, "A1:B3", "A1:C3", BY_A);
}

#[gpui_kit::test]
fn the_active_cell_stays_when_the_selection_grows_away_from_it(cx: &mut TestAppContext) {
    for selection in ["A1:A3", "C1:C3"] {
        let mut app = Harness::open(cx, records());
        app.select(selection);
        let before = active(&mut app);
        app.dispatch(actions::SortDescending);
        app.answer_prompt(t!("sort.warning.expand"));
        assert_eq!(active(&mut app), before, "{selection}");
        assert_eq!(selected(&mut app), range("A1:C3"), "{selection}");
    }
}

#[gpui_kit::test]
fn expanding_stops_before_a_blank_column_and_takes_only_the_selected_rows(cx: &mut TestAppContext) {
    let mut book = records();
    for cell in ["E1", "E2", "E3", "A4"] {
        book.set_input(SHEET, at(cell), "apart").unwrap();
    }
    book.set_input(SHEET, at("B4"), "5").unwrap();
    let mut app = Harness::open(cx, book);
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(selected(&mut app), range("A1:C3"));
    assert_eq!(rows(&mut app), BY_B);
    assert_eq!(app.input("A4"), "apart");
    assert_eq!(app.input("B4"), "5");
}

#[gpui_kit::test]
fn continuing_sorts_only_the_selection(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.continue"));
    assert_eq!(rows(&mut app), ONLY_B);
    assert_eq!(selected(&mut app), range("B1:B3"));
    app.undo();
    assert_eq!(rows(&mut app), AS_TYPED);
}

#[gpui_kit::test]
fn cancelling_changes_nothing_and_says_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    let depth = undo_depth(&mut app);
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("button.cancel"));
    assert_eq!(rows(&mut app), AS_TYPED);
    assert_eq!(selected(&mut app), range("B1:B3"));
    assert_eq!(undo_depth(&mut app), depth);
    assert!(app.notice_texts().is_empty());
    assert!(!asks(&mut app));
}

#[gpui_kit::test]
fn a_selection_of_the_whole_table_sorts_at_once(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:C3");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), BY_A);
}

#[gpui_kit::test]
fn one_cell_sorts_its_region_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B2");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), BY_B);
}

fn sorted_alone(cx: &mut TestAppContext, beside: &[(&str, &str)], styled: Option<&str>) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("B2", "3"), ("B3", "1"), ("B4", "2")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    for (cell, text) in beside {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    if let Some(cells) = styled {
        book.apply_style(SHEET, range(cells), StyleChange::Bold(true))
            .unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B2:B4");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app), "{beside:?}");
    assert_eq!(
        ["B2", "B3", "B4"].map(|cell| app.input(cell)),
        ["1", "2", "3"]
    );
}

#[gpui_kit::test]
fn data_beside_only_in_other_rows_does_not_ask(cx: &mut TestAppContext) {
    sorted_alone(
        cx,
        &[("A1", "x"), ("C1", "x"), ("A5", "x"), ("C5", "x")],
        None,
    );
}

#[gpui_kit::test]
fn data_past_a_blank_column_does_not_ask(cx: &mut TestAppContext) {
    sorted_alone(cx, &[("D2", "x"), ("D3", "x"), ("D4", "x")], None);
}

#[gpui_kit::test]
fn a_blank_cell_with_a_format_beside_does_not_ask(cx: &mut TestAppContext) {
    sorted_alone(cx, &[], Some("A2:C4"));
}

#[gpui_kit::test]
fn a_formula_beside_that_shows_nothing_asks(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("B1", "2"), ("B2", "1"), ("C2", "=\"\"")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("B1:B2");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
}

#[gpui_kit::test]
fn one_row_has_nothing_to_sort_and_does_not_ask(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:B1");
    app.dispatch(actions::SortAscending);
    assert!(!asks(&mut app));
    let refused = t!("notice.nothing_to_sort").to_string();
    assert!(app.notice_texts().contains(&refused));
}

#[gpui_kit::test]
fn whole_columns_ask_and_expand_to_the_whole_columns_beside(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:A1048576");
    app.dispatch(actions::SortAscending);
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(selected(&mut app), range("A1:C1048576"));
}

#[gpui_kit::test]
fn the_sort_of_a_filter_list_does_not_ask(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "Name"),
        ("B1", "Total"),
        ("A2", "c"),
        ("B2", "3"),
        ("A3", "a"),
        ("B3", "1"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    app.select("B1:B3");
    app.press("alt-down");
    // Back from the search box to the menu's first item, Sort Smallest to Largest.
    app.press("shift-tab");
    app.press("enter");
    assert!(!asks(&mut app));
    assert_eq!(["A2", "A3"].map(|cell| app.input(cell)), ["a", "c"]);
}

fn stale_answer(cx: &mut TestAppContext, answer: &str, change: impl FnOnce(&mut Harness<'_>)) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    app.dispatch(actions::SortAscending);
    change(&mut app);
    app.answer_prompt(answer);
    assert_eq!(rows(&mut app), AS_TYPED);
    let refused = t!("sort.warning.stale").to_string();
    assert!(app.notice_texts().contains(&refused), "{answer}");
}

#[gpui_kit::test]
fn nothing_is_sorted_when_the_workbook_changed_during_the_question(cx: &mut TestAppContext) {
    for answer in [t!("sort.warning.expand"), t!("sort.warning.continue")] {
        stale_answer(cx, answer, |app| write_behind(app, "D9"));
    }
}

#[gpui_kit::test]
fn nothing_is_sorted_when_the_selection_moved_during_the_question(cx: &mut TestAppContext) {
    for answer in [t!("sort.warning.expand"), t!("sort.warning.continue")] {
        stale_answer(cx, answer, |app| app.select("C1:C3"));
    }
}

fn large_records() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let lines: Vec<Vec<String>> = (1..=LARGE_ROWS)
        .rev()
        .map(|number| vec![number.to_string(), format!("r{number}")])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &lines).unwrap();
    // Widens the used area past what is read on the spot.
    book.set_input(SHEET, at("H1"), "x").unwrap();
    book
}

#[gpui_kit::test]
fn a_large_sheet_is_read_in_the_background_before_the_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, large_records());
    app.select(&format!("A1:A{LARGE_ROWS}"));
    app.dispatch_unsettled(actions::SortAscending);
    assert!(!asks(&mut app));
    app.settle();
    assert!(asks(&mut app));
    app.answer_prompt(t!("sort.warning.expand"));
    for row in [1, 2, LARGE_ROWS] {
        assert_eq!(app.input(&format!("A{row}")), row.to_string());
        assert_eq!(app.input(&format!("B{row}")), format!("r{row}"));
    }
}

#[gpui_kit::test]
fn an_edit_before_a_large_sheet_is_read_drops_the_sort_without_a_question(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, large_records());
    app.select(&format!("A1:A{LARGE_ROWS}"));
    app.dispatch_unsettled(actions::SortAscending);
    write_behind(&mut app, "J1");
    app.settle();
    assert!(!asks(&mut app));
    assert_eq!(app.input("A1"), LARGE_ROWS.to_string());
    let refused = t!("region.stale").to_string();
    assert!(app.notice_texts().contains(&refused));
}

#[gpui_kit::test]
fn a_sort_given_while_an_edit_runs_never_leaves_the_data_beside_behind(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("B1:B3");
    write_behind(&mut app, "E9");
    app.dispatch_unsettled(actions::SortAscending);
    app.settle();
    assert!(!asks(&mut app));
    assert_eq!(rows(&mut app), AS_TYPED);
    let refused = t!("sort.warning.still_calculating").to_string();
    assert!(app.notice_texts().contains(&refused));
}

#[gpui_kit::test]
fn a_sort_given_while_an_edit_runs_follows_it_with_nothing_beside(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, records());
    app.select("A1:C3");
    write_behind(&mut app, "E9");
    app.dispatch_unsettled(actions::SortAscending);
    app.settle();
    assert_eq!(rows(&mut app), BY_A);
    assert_eq!(app.input("E9"), "written");
}
