use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn column(values: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = values.iter().map(|value| vec![value.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn highlighted(app: &mut Harness<'_>, a1: &str) -> bool {
    app.with_workbook(|workbook, sheet| {
        let pos = CellPos::parse_a1(a1).unwrap();
        workbook.shown_style(sheet, pos).unwrap().fill.is_some()
    })
}

#[gpui_kit::test]
fn text_to_columns_finish_splits_the_cells_and_one_undo_takes_them_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a;b", "c;d"]));
    app.select("A1:A2");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsSemicolon);
    app.dispatch(actions::TextToColumnsFinish);
    assert_eq!(app.input("A1"), "a");
    assert_eq!(app.input("B1"), "b");
    assert_eq!(app.input("A2"), "c");
    assert_eq!(app.input("B2"), "d");
    app.undo();
    assert_eq!(app.input("A1"), "a;b");
    assert_eq!(app.input("A2"), "c;d");
    assert_eq!(app.input("B1"), "");
    assert_eq!(app.input("B2"), "");
}

#[gpui_kit::test]
fn fill_series_fills_the_selection_and_one_undo_empties_it_again(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1", "", "", ""]));
    app.select("A1:A4");
    app.dispatch(actions::FillSeries);
    app.dispatch(actions::ApplyFillSeries);
    assert_eq!(app.input("A2"), "2");
    assert_eq!(app.input("A4"), "4");
    app.undo();
    assert_eq!(app.input("A1"), "1");
    assert_eq!(app.input("A2"), "");
    assert_eq!(app.input("A4"), "");
}

#[gpui_kit::test]
fn a_greater_than_rule_highlights_only_the_cells_above_the_value(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1", "5", "20"]));
    app.select("A1:A3");
    app.dispatch(actions::CondGreaterThan);
    app.type_text("10");
    app.dispatch(actions::ApplyCondFmt);
    assert!(highlighted(&mut app, "A3"));
    assert!(!highlighted(&mut app, "A2"));
    assert!(!highlighted(&mut app, "A1"));
    app.undo();
    assert!(!highlighted(&mut app, "A3"));
}

#[gpui_kit::test]
fn the_fill_down_shortcut_copies_the_top_cell_and_one_undo_takes_the_copies_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, column(&["7", "", ""]));
    app.select("A1:A3");
    app.press("ctrl-d");
    assert_eq!(app.input("A2"), "7");
    assert_eq!(app.input("A3"), "7");
    app.undo();
    assert_eq!(app.input("A2"), "");
    assert_eq!(app.input("A3"), "");
}
