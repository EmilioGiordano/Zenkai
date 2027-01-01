use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::command_paths::{notice_texts, staircase};
use super::harness::Harness;
use super::region_scan::IN_PLACE_USED_CELLS;
use super::remove_duplicates::Duplicates;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const TABLE_ROWS: usize = 1_000_001;
const WHOLE: &str = "A1:C1000001";

fn long_table() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let ids: Vec<Vec<String>> = std::iter::once("ID".to_string())
        .chain((1..TABLE_ROWS).map(|id| id.to_string()))
        .map(|value| vec![value])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &ids).unwrap();
    let others = [["Name", "Total"], ["Ana", "5"], ["Bruno", "7"]];
    let others: Vec<Vec<String>> = others
        .iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect();
    let origin = CellPos::parse_a1("B1").unwrap();
    book.set_inputs(SHEET, origin, &others).unwrap();
    book
}

fn small_table() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = [["Name", "Total"], ["Ana", "5"], ["Bruno", "7"]];
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| row.iter().map(ToString::to_string).collect())
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn whole() -> Range {
    Range::parse_a1(WHOLE).unwrap()
}

fn selected(app: &mut Harness<'_>) -> Range {
    app.update(|workspace, cx| workspace.grid.read(cx).selection().range())
}

#[gpui_kit::test]
fn select_current_region_takes_a_table_past_a_million_rows_from_any_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    for start in ["A1", "B2", "C3", "A500000"] {
        app.select(start);
        app.dispatch(actions::SelectCurrentRegion);
        assert_eq!(selected(&mut app), whole(), "from {start}");
    }
}

#[gpui_kit::test]
fn select_current_region_on_a_small_sheet_selects_its_table(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, small_table());
    app.select("B2");
    app.dispatch(actions::SelectCurrentRegion);
    assert_eq!(selected(&mut app), Range::parse_a1("A1:B3").unwrap());
}

fn refuses_to_select_a_region_it_cannot_find(cx: &mut TestAppContext, steps: u32) {
    let mut app = Harness::open(cx, staircase(steps));
    app.select("A1");
    app.dispatch(actions::SelectCurrentRegion);
    assert_eq!(selected(&mut app), Range::parse_a1("A1").unwrap());
    assert!(notice_texts(&mut app).contains(&t!("region.too_scattered").to_string()));
}

const SMALL_STEPS: u32 = 300;
const LARGE_STEPS: u32 = 400;
const _: () = assert!(SMALL_STEPS * SMALL_STEPS <= IN_PLACE_USED_CELLS as u32);
const _: () = assert!(LARGE_STEPS * LARGE_STEPS > IN_PLACE_USED_CELLS as u32);

#[gpui_kit::test]
fn a_region_over_budget_in_a_small_sheet_is_refused_and_the_selection_stays(
    cx: &mut TestAppContext,
) {
    refuses_to_select_a_region_it_cannot_find(cx, SMALL_STEPS);
}

#[gpui_kit::test]
fn a_region_over_budget_in_a_large_sheet_is_refused_and_the_selection_stays(
    cx: &mut TestAppContext,
) {
    refuses_to_select_a_region_it_cannot_find(cx, LARGE_STEPS);
}

#[gpui_kit::test]
fn sort_from_one_cell_reaches_the_engine_with_the_whole_table(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch(actions::SortAscending);
    assert_eq!(selected(&mut app), whole());
    let refusal = t!("notice.sort_too_many_cells").to_string();
    assert!(notice_texts(&mut app).contains(&refusal));
    assert_eq!(app.input("A2"), "1");
}

#[gpui_kit::test]
fn sort_from_one_cell_on_a_small_sheet_sorts_its_table(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, small_table());
    app.select("B2");
    app.dispatch(actions::SortDescending);
    assert_eq!(app.input("A2"), "Bruno");
    assert_eq!(app.input("A3"), "Ana");
}

#[gpui_kit::test]
fn a_row_hidden_by_hand_stays_in_place_in_a_sort(cx: &mut TestAppContext) {
    let mut book = small_table();
    let another = vec![vec!["Carla".to_string(), "9".to_string()]];
    let origin = CellPos::parse_a1("A4").unwrap();
    book.set_inputs(SHEET, origin, &another).unwrap();
    let hidden = Range::parse_a1("A2").unwrap();
    book.set_rows_hidden(SHEET, hidden, true).unwrap();
    let mut app = Harness::open(cx, book);
    app.select("B3");
    app.dispatch(actions::SortDescending);
    let names = ["A1", "A2", "A3", "A4"].map(|at| app.input(at));
    assert_eq!(names, ["Name", "Ana", "Carla", "Bruno"]);
    app.dispatch(actions::Undo);
    let names = ["A1", "A2", "A3", "A4"].map(|at| app.input(at));
    assert_eq!(names, ["Name", "Ana", "Bruno", "Carla"]);
}

#[gpui_kit::test]
fn whole_columns_are_sorted_and_undone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, small_table());
    app.select("A1:B1048576");
    app.dispatch(actions::SortDescending);
    assert_eq!(app.input("A1"), "Name");
    assert_eq!(app.input("A2"), "Bruno");
    assert_eq!(app.input("B3"), "5");
    assert!(notice_texts(&mut app).is_empty());
    app.dispatch(actions::Undo);
    assert_eq!(app.input("A2"), "Ana");
    assert_eq!(app.input("B3"), "7");
}

#[gpui_kit::test]
fn remove_duplicates_from_one_cell_takes_a_table_past_a_million_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch(actions::RemoveDuplicates);
    let scope = app.update(|workspace, _| match &workspace.duplicates {
        Duplicates::Dialog(dialog) => Some(dialog.state.scope()),
        _ => None,
    });
    assert!(scope.expect("the dialog opens").contains(WHOLE));
    assert_eq!(selected(&mut app), whole());
}

#[gpui_kit::test]
fn generate_data_from_one_cell_lays_out_a_table_past_a_million_rows(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch(actions::GenerateData);
    let range = app.update(|workspace, cx| {
        workspace
            .render_generate()
            .map(|dialog| dialog.read(cx).range_text())
    });
    assert_eq!(range, Some(WHOLE.to_string()));
}

#[gpui_kit::test]
fn generate_data_refuses_a_region_it_cannot_find(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, staircase(400));
    app.select("A1");
    app.dispatch(actions::GenerateData);
    assert!(app.update(|workspace, _| workspace.render_generate().is_none()));
    assert!(notice_texts(&mut app).contains(&t!("region.too_scattered").to_string()));
}

#[gpui_kit::test]
fn remove_duplicates_refuses_a_region_it_cannot_find(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, staircase(400));
    app.select("A1");
    app.dispatch(actions::RemoveDuplicates);
    assert!(notice_texts(&mut app).contains(&t!("dedupe.too_large").to_string()));
}

const SORT_ROWS: usize = 20_000;

fn descending_column_on_a_wide_used_area() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let column: Vec<Vec<String>> = (1..=SORT_ROWS)
        .rev()
        .map(|value| vec![value.to_string()])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &column).unwrap();
    book.set_input(SHEET, CellPos::parse_a1("F1").unwrap(), "x")
        .unwrap();
    book
}

fn edit_cell(app: &mut Harness<'_>, a1: &'static str) {
    let pos = CellPos::parse_a1(a1).unwrap();
    let queued = app.update_in(|workspace, window, cx| {
        workspace.edit(window, cx, move |workbook| {
            workbook.set_input(SHEET, pos, "edited")
        })
    });
    assert!(queued, "the edit to {a1} is queued");
}

fn move_selection(app: &mut Harness<'_>, a1: &str) {
    let pos = CellPos::parse_a1(a1).unwrap();
    app.update_in(|workspace, _, cx| {
        workspace
            .grid
            .update(cx, |grid, cx| grid.select(pos, pos, cx))
    });
}

fn said(app: &mut Harness<'_>, text: &str) -> bool {
    notice_texts(app).iter().any(|notice| notice == text)
}

#[gpui_kit::test]
fn an_edit_before_the_scan_ends_drops_the_region_with_a_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch_unsettled(actions::SelectCurrentRegion);
    edit_cell(&mut app, "E1");
    app.settle();
    assert_eq!(selected(&mut app), Range::parse_a1("B2").unwrap());
    assert!(said(&mut app, t!("region.stale")));
}

#[gpui_kit::test]
fn a_selection_move_before_the_scan_ends_drops_the_region_without_a_notice(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch_unsettled(actions::SelectCurrentRegion);
    move_selection(&mut app, "C3");
    app.settle();
    assert_eq!(selected(&mut app), Range::parse_a1("C3").unwrap());
    assert!(!said(&mut app, t!("region.stale")));
}

#[gpui_kit::test]
fn an_edit_before_the_scan_ends_leaves_the_sort_unwritten(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, descending_column_on_a_wide_used_area());
    app.select("A5");
    app.dispatch_unsettled(actions::SortAscending);
    edit_cell(&mut app, "H1");
    app.settle();
    assert_eq!(app.input("A1"), SORT_ROWS.to_string());
    assert_eq!(selected(&mut app), Range::parse_a1("A5").unwrap());
    assert!(said(&mut app, t!("region.stale")));
}

#[gpui_kit::test]
fn a_selection_move_before_the_scan_ends_leaves_the_sort_unwritten(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, descending_column_on_a_wide_used_area());
    app.select("A5");
    app.dispatch_unsettled(actions::SortAscending);
    move_selection(&mut app, "A9");
    app.settle();
    assert_eq!(app.input("A1"), SORT_ROWS.to_string());
    assert_eq!(selected(&mut app), Range::parse_a1("A9").unwrap());
    assert!(!said(&mut app, t!("region.stale")));
}

#[gpui_kit::test]
fn dispatching_the_sort_twice_while_it_scans_sorts_once_without_a_notice(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, descending_column_on_a_wide_used_area());
    app.select("A5");
    app.dispatch_unsettled(actions::SortAscending);
    app.dispatch_unsettled(actions::SortAscending);
    app.settle();
    assert_eq!(app.input("A1"), "1");
    assert_eq!(app.input("A20000"), SORT_ROWS.to_string());
    assert_eq!(
        selected(&mut app),
        Range::parse_a1(&format!("A1:A{SORT_ROWS}")).unwrap()
    );
    assert!(!said(&mut app, t!("region.stale")));
}

#[gpui_kit::test]
fn an_edit_queued_before_ctrl_a_on_a_small_sheet_is_waited_for(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, small_table());
    app.select("B2");
    edit_cell(&mut app, "A4");
    app.dispatch_unsettled(actions::SelectCurrentRegion);
    assert_eq!(selected(&mut app), Range::parse_a1("B2").unwrap());
    assert!(said(&mut app, t!("notice.still_calculating")));
    app.dispatch(actions::SelectCurrentRegion);
    assert_eq!(selected(&mut app), Range::parse_a1("A1:B4").unwrap());
}

#[gpui_kit::test]
fn an_edit_queued_before_the_sort_on_a_small_sheet_is_waited_for(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, small_table());
    app.select("B2");
    edit_cell(&mut app, "A4");
    app.dispatch_unsettled(actions::SortDescending);
    assert!(said(&mut app, t!("notice.still_calculating")));
    app.settle();
    assert_eq!(app.input("A2"), "Ana");
}

#[gpui_kit::test]
fn opening_generate_data_twice_while_it_scans_opens_one_dialog(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch_unsettled(actions::GenerateData);
    app.dispatch_unsettled(actions::GenerateData);
    app.settle();
    assert!(app.update(|workspace, _| workspace.render_generate().is_some()));
    assert!(!said(&mut app, t!("region.stale")));
}
