// Spec: as in Excel, a sort leaves the selected cells and the scroll where they were, but for one
// cell out of view, which it scrolls back to (#1201).
use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::ViewState;
use zenkai_i18n::t;
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;

const ROWS: usize = 3_000;

// Titles over two columns of numbers, where one goes down as the other goes up.
fn long_table(cx: &mut TestAppContext) -> Harness<'_> {
    let titles = vec!["Down".to_string(), "Up".to_string()];
    let records = (1..ROWS).map(|row| vec![(ROWS - row).to_string(), row.to_string()]);
    let rows: Vec<Vec<String>> = std::iter::once(titles).chain(records).collect();
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    Harness::open(cx, book)
}

fn view(app: &mut Harness<'_>) -> ViewState {
    app.update(|workspace, cx| workspace.grid.read(cx).view_state())
}

fn first_and_last(app: &mut Harness<'_>) -> [String; 2] {
    [app.input("A2"), app.input(&format!("A{ROWS}"))]
}

fn scrolled_from_the_top(app: &mut Harness<'_>) -> ViewState {
    app.wheel_down_over("grid", 30.0);
    let scrolled = view(app);
    assert!(scrolled.top.get() > 0);
    scrolled
}

#[gpui_kit::test]
fn a_sort_from_a_cell_in_view_its_undo_and_its_redo_move_nothing(cx: &mut TestAppContext) {
    let mut app = long_table(cx);
    app.select("A1500");
    let before = view(&mut app);
    assert!(before.top.get() > 0);
    app.dispatch(actions::SortAscending);
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    assert_eq!(view(&mut app), before);
    app.dispatch(actions::Undo);
    assert_eq!(first_and_last(&mut app), ["2999", "1"]);
    assert_eq!(view(&mut app), before);
    app.dispatch(actions::Redo);
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    assert_eq!(view(&mut app), before);
}

// The sort used to move the active cell to column A, which was the key of the next one.
#[gpui_kit::test]
fn a_second_sort_from_the_same_cell_keeps_its_key(cx: &mut TestAppContext) {
    let mut app = long_table(cx);
    app.select("B3");
    let before = view(&mut app);
    app.dispatch(actions::SortDescending);
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    app.dispatch(actions::SortAscending);
    assert_eq!(first_and_last(&mut app), ["2999", "1"]);
    assert_eq!(view(&mut app), before);
}

#[gpui_kit::test]
fn a_sort_from_a_cell_out_of_view_scrolls_back_to_it(cx: &mut TestAppContext) {
    let mut app = long_table(cx);
    app.select("B3");
    let before = scrolled_from_the_top(&mut app);
    assert!(before.top.get() > 2);
    app.dispatch(actions::SortDescending);
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    let after = view(&mut app);
    assert_eq!(after.selection, before.selection);
    assert!(after.top.get() <= 2, "top is {:?}", after.top);
}

#[gpui_kit::test]
fn a_sort_from_the_palette_moves_nothing(cx: &mut TestAppContext) {
    let mut app = long_table(cx);
    app.select("A1500");
    let before = view(&mut app);
    app.press("ctrl-shift-p");
    app.type_text(t!("palette.sort_ascending"));
    app.press("enter");
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    assert_eq!(view(&mut app), before);
}

#[gpui_kit::test]
fn a_sort_from_the_filter_menu_moves_nothing(cx: &mut TestAppContext) {
    let mut app = long_table(cx);
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    app.select("A1");
    let before = view(&mut app);
    app.press("alt-down");
    // Back from the search box to the first item of the menu, which sorts up.
    app.press("shift-tab");
    app.press("enter");
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    assert_eq!(view(&mut app), before);
}

#[gpui_kit::test]
fn expanding_the_sort_of_a_column_moves_nothing(cx: &mut TestAppContext) {
    let mut app = long_table(cx);
    app.select(&format!("A1:A{ROWS}"));
    let before = scrolled_from_the_top(&mut app);
    app.dispatch(actions::SortAscending);
    app.answer_prompt(t!("sort.warning.expand"));
    assert_eq!(first_and_last(&mut app), ["1", "2999"]);
    assert_eq!(app.input("B2"), "2999");
    assert_eq!(view(&mut app), before);
}
