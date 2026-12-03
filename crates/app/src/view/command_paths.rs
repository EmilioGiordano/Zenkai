use gpui_kit::{TestAppContext, px};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, Range, SheetId};

use super::harness::{Harness, window_area};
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

#[gpui_kit::test]
fn a_harness_workspace_never_writes_the_session_or_the_recent_files(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["1"]));
    app.update(|workspace, cx| {
        workspace.persist_session(cx);
        workspace.remember_recent(std::path::Path::new("book.xlsx"), cx);
    });
    app.settle();
    let (session_kept, session_queued, session_writing, recent_writes) =
        app.update(|workspace, _| {
            (
                workspace.saved_session.is_some(),
                workspace.unwritten_session.is_some(),
                workspace.session_writing,
                workspace
                    .recent_saves
                    .load(std::sync::atomic::Ordering::SeqCst),
            )
        });
    assert!(!session_kept && !session_queued && !session_writing);
    assert_eq!(recent_writes, 0);
}

#[gpui_kit::test]
fn text_to_columns_opens_its_wizard_on_a_selection_that_starts_below_a1(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("A2:A3");
    app.dispatch(actions::TextToColumns);
    assert!(app.update(|workspace, _| workspace.text_columns_open()));
}

fn assert_drawn_inside_the_window(app: &mut Harness<'_>, selector: &'static str) {
    let panel = app
        .drawn_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    assert!(panel.size.width > px(0.0) && panel.size.height > px(0.0));
    assert!(
        panel.is_contained_within(&window_area()),
        "{selector} is at {panel:?}, outside the window {:?}",
        window_area()
    );
}

#[gpui_kit::test]
fn the_text_to_columns_wizard_is_drawn_inside_the_window(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("A2:A3");
    app.dispatch(actions::TextToColumns);
    assert_drawn_inside_the_window(&mut app, "text-columns-dialog");
}

#[gpui_kit::test]
fn fill_series_opens_after_a_text_to_columns_wizard_is_closed(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("A2:A3");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::CloseTextToColumns);
    assert!(!app.update(|workspace, _| workspace.text_columns_open()));
    app.dispatch(actions::FillSeries);
    assert!(app.update(|workspace, _| workspace.fill_series_is_open()));
}

#[gpui_kit::test]
fn a_refused_text_to_columns_leaves_no_session_and_fill_series_still_opens(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, column(&["7", "ana,10", "bea,20"]));
    app.select("C1:C3");
    app.dispatch(actions::TextToColumns);
    assert!(!app.update(|workspace, _| workspace.text_columns_open()));
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    assert!(app.update(|workspace, _| workspace.fill_series_is_open()));
}

#[gpui_kit::test]
fn the_text_to_columns_advanced_dialog_is_drawn_inside_the_window(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, column(&["a;b", "c;d"]));
    app.select("A1:A2");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsAdvanced);
    assert_drawn_inside_the_window(&mut app, "text-columns-advanced");
}

#[gpui_kit::test]
fn the_text_to_columns_replace_confirmation_is_drawn_inside_the_window(cx: &mut TestAppContext) {
    let mut book = column(&["a;b", "c;d"]);
    book.set_inputs(
        SHEET,
        CellPos::parse_a1("B1").unwrap(),
        &[vec!["kept".to_string()]],
    )
    .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1:A2");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsSemicolon);
    app.dispatch(actions::TextToColumnsFinish);
    assert_drawn_inside_the_window(&mut app, "text-columns-confirm");
    assert_eq!(app.input("B1"), "kept");
}

// A text header over names, amounts and dates, each date with a format of its own.
fn people() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = [
        ["Name", "Amount", "When"],
        ["Carol", "30", "45361"],
        ["Alice", "10", "45296"],
        ["Bob", "20", "45342"],
    ]
    .iter()
    .map(|row| row.iter().map(ToString::to_string).collect())
    .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    for (a1, format) in [
        ("C2", "yyyy-mm-dd"),
        ("C3", "dd/mm/yyyy"),
        ("C4", "m/d/yyyy"),
    ] {
        let at = CellPos::parse_a1(a1).unwrap();
        book.set_number_format(SHEET, Range::single(at), format)
            .unwrap();
    }
    book
}

// A row of the table: its name, its amount and its date with the format it shows in.
type Line = (String, String, Option<f64>, String);

fn table(app: &mut Harness<'_>) -> Vec<Line> {
    app.with_workbook(|workbook, sheet| {
        (1..=4)
            .map(|row| {
                let at = |col: &str| CellPos::parse_a1(&format!("{col}{row}")).unwrap();
                let date = workbook.cell(sheet, at("C"));
                (
                    workbook.input(sheet, at("A")),
                    workbook.input(sheet, at("B")),
                    date.number,
                    date.style.num_fmt,
                )
            })
            .collect()
    })
}

fn row(name: &str, amount: &str, date: Option<f64>, format: &str) -> Line {
    (
        name.to_string(),
        amount.to_string(),
        date,
        format.to_string(),
    )
}

fn sorted_people() -> Vec<Line> {
    vec![
        row("Name", "Amount", None, "general"),
        row("Alice", "10", Some(45296.0), "dd/mm/yyyy"),
        row("Bob", "20", Some(45342.0), "m/d/yyyy"),
        row("Carol", "30", Some(45361.0), "yyyy-mm-dd"),
    ]
}

#[gpui_kit::test]
fn sort_a_to_z_from_one_cell_keeps_the_header_and_moves_each_date_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    let before = table(&mut app);
    app.select("A2");
    app.dispatch(actions::SortAscending);
    assert_eq!(table(&mut app), sorted_people());
    app.undo();
    assert_eq!(table(&mut app), before);
}

#[gpui_kit::test]
fn the_filter_dropdown_sort_keeps_the_header_and_moves_each_date_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, people());
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    let before = table(&mut app);
    app.select("B1");
    app.press("alt-down");
    // Back from the search box to the menu's first item, Sort Smallest to Largest.
    app.press("shift-tab");
    app.press("enter");
    assert_eq!(table(&mut app), sorted_people());
    app.undo();
    assert_eq!(table(&mut app), before);
}
