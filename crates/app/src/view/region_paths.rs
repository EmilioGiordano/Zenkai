use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId};

use super::command_paths::{notice_texts, staircase};
use super::harness::Harness;
use super::remove_duplicates::Duplicates;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const TABLE_ROWS: usize = 1_000_001;
const WHOLE: &str = "A1:C1000001";

// Column A runs past the million rows; the other two hold a few rows, so the table stays
// cheap to build while its region is 3,000,003 cells, past the old 2,000,000 cap.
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

// 90,000 cells of used area are scanned in place, 160,000 on the worker.
#[gpui_kit::test]
fn a_region_over_budget_in_a_small_sheet_is_refused_and_the_selection_stays(
    cx: &mut TestAppContext,
) {
    refuses_to_select_a_region_it_cannot_find(cx, 300);
}

#[gpui_kit::test]
fn a_region_over_budget_in_a_large_sheet_is_refused_and_the_selection_stays(
    cx: &mut TestAppContext,
) {
    refuses_to_select_a_region_it_cannot_find(cx, 400);
}

#[gpui_kit::test]
fn sort_from_one_cell_reaches_the_engine_with_the_whole_table(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, long_table());
    app.select("B2");
    app.dispatch(actions::SortAscending);
    assert_eq!(selected(&mut app), whole());
    let refusal = "sorting 3000003 cells at once is not supported";
    assert!(
        notice_texts(&mut app)
            .iter()
            .any(|text| text.contains(refusal))
    );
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
