use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, DEFAULT_COL_WIDTH, SheetId};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1:A2 and C1:C2 hold numbers; E1 is outside both areas.
fn two_columns() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [
        ("A1", "1"),
        ("A2", "2"),
        ("C1", "3"),
        ("C2", "4"),
        ("E1", "5"),
    ] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn inputs(app: &mut Harness<'_>) -> Vec<String> {
    ["A1", "A2", "C1", "C2", "E1"]
        .iter()
        .map(|cell| app.input(cell))
        .collect()
}

fn is_bold(app: &mut Harness<'_>, a1: &str) -> bool {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).style.bold)
}

fn area_count(app: &mut Harness<'_>) -> usize {
    app.update(|workspace, cx| workspace.selected_areas(cx).len())
}

#[gpui_kit::test]
fn delete_after_select_dependents_clears_both_areas_and_one_undo_restores_them(
    cx: &mut TestAppContext,
) {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in [("A1", "7"), ("B2", "=A1"), ("D5", "=A1*2")] {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.press("ctrl-]");
    assert_eq!(area_count(&mut app), 2);
    app.press("delete");
    assert_eq!(app.input("B2"), "");
    assert_eq!(app.input("D5"), "");
    assert_eq!(app.input("A1"), "7");
    app.undo();
    assert_eq!(app.input("B2"), "=A1");
    assert_eq!(app.input("D5"), "=A1*2");
}

#[gpui_kit::test]
fn delete_clears_every_area_and_one_undo_restores_them_all(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.press("delete");
    assert_eq!(inputs(&mut app), ["", "", "", "", "5"]);
    app.undo();
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
}

#[gpui_kit::test]
fn bold_applies_to_every_area_and_one_undo_takes_it_from_all(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::ToggleBold);
    for cell in ["A1", "A2", "C1", "C2"] {
        assert!(is_bold(&mut app, cell), "{cell}");
    }
    assert!(!is_bold(&mut app, "E1"));
    assert_eq!(area_count(&mut app), 2, "the selection stays as it was");
    app.undo();
    for cell in ["A1", "A2", "C1", "C2"] {
        assert!(!is_bold(&mut app, cell), "{cell}");
    }
}

#[gpui_kit::test]
fn clear_formats_and_clear_all_reach_every_area(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::ToggleBold);
    app.dispatch(actions::ClearFormats);
    assert!(!is_bold(&mut app, "A2"));
    assert!(!is_bold(&mut app, "C1"));
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
    app.dispatch(actions::ClearAll);
    assert_eq!(inputs(&mut app), ["", "", "", "", "5"]);
    app.undo();
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"]);
}

#[gpui_kit::test]
fn auto_fit_column_width_reaches_every_area_in_one_undo_step(cx: &mut TestAppContext) {
    let mut book = two_columns();
    book.set_input(SHEET, at("C2"), "a long piece of text")
        .unwrap();
    let mut app = Harness::open(cx, book);
    let width_of_c = |app: &mut Harness<'_>| {
        app.with_workbook(|workbook, sheet| {
            let column = at("C1").col;
            workbook
                .sizes(sheet)
                .columns
                .iter()
                .find(|span| span.first <= column && column <= span.last)
                .map_or(DEFAULT_COL_WIDTH, |span| span.width)
        })
    };
    let before = width_of_c(&mut app);
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(actions::AutoFitColumnWidth);
    assert!(width_of_c(&mut app) > before, "column C was fitted");
    app.undo();
    assert_eq!(width_of_c(&mut app), before, "one undo takes it back");
}

fn assert_refused<A: Action>(cx: &mut TestAppContext, action: A) {
    let name = action.name();
    let mut app = Harness::open(cx, two_columns());
    app.select_areas(&["A1:A2", "C1:C2"]);
    app.dispatch(action);
    assert!(
        app.notice_texts()
            .contains(&t!("notice.multiple_selections").to_string()),
        "{name} says it won't work on multiple selections"
    );
    assert_eq!(inputs(&mut app), ["1", "2", "3", "4", "5"], "{name}");
    assert_eq!(area_count(&mut app), 2, "{name} keeps the selection");
    assert!(
        app.update(|workspace, _| workspace.clipboard_source.is_none()),
        "{name} copies nothing"
    );
}

#[gpui_kit::test]
fn cut_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::Cut);
}

#[gpui_kit::test]
fn copy_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::Copy);
}

#[gpui_kit::test]
fn sort_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::SortAscending);
}

#[gpui_kit::test]
fn fill_down_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::FillDown);
}

#[gpui_kit::test]
fn inserting_rows_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::InsertRows);
}

#[gpui_kit::test]
fn remove_duplicates_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::RemoveDuplicates);
}

#[gpui_kit::test]
fn a_filter_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::ToggleAutoFilter);
}

#[gpui_kit::test]
fn text_to_columns_is_refused_on_several_areas(cx: &mut TestAppContext) {
    assert_refused(cx, actions::TextToColumns);
}
