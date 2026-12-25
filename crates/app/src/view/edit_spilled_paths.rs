use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1 fills A1:A3 with 1, 2 and 3.
fn open_filled(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "=SEQUENCE(3)").unwrap();
    let mut app = Harness::open(cx, book);
    assert_eq!(shown(&mut app), ["1", "2", "3"]);
    app
}

fn shown(app: &mut Harness<'_>) -> [String; 3] {
    app.with_workbook(|book, sheet| ["A1", "A2", "A3"].map(|a1| book.cell(sheet, at(a1)).text))
}

fn steps(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|book, _| book.undo_depth())
}

fn is_dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().unwrap().dirty)
}

fn is_editing(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, cx| workspace.grid.read(cx).editor().is_some())
}

// Issue 796: the value on show was written over the cell, and the formula gave #SPILL!.
fn leaves_the_array(app: &mut Harness<'_>, keys: &[&str]) {
    let before = steps(app);
    app.select("A2");
    app.press("f2");
    assert!(is_editing(app));
    for key in keys {
        app.press(key);
    }
    assert!(!is_editing(app));
    assert_eq!(shown(app), ["1", "2", "3"]);
    assert_eq!(steps(app), before);
    assert!(!is_dirty(app));
}

#[gpui_kit::test]
fn enter_without_a_change_leaves_a_cell_an_array_fills(cx: &mut TestAppContext) {
    leaves_the_array(&mut open_filled(cx), &["enter"]);
}

#[gpui_kit::test]
fn tab_without_a_change_leaves_a_cell_an_array_fills(cx: &mut TestAppContext) {
    leaves_the_array(&mut open_filled(cx), &["tab"]);
}

#[gpui_kit::test]
fn ctrl_enter_without_a_change_leaves_a_cell_an_array_fills(cx: &mut TestAppContext) {
    leaves_the_array(&mut open_filled(cx), &["ctrl-enter"]);
}

// The second F2 lets the arrows leave the cell.
#[gpui_kit::test]
fn an_arrow_without_a_change_leaves_a_cell_an_array_fills(cx: &mut TestAppContext) {
    leaves_the_array(&mut open_filled(cx), &["f2", "down"]);
}

#[gpui_kit::test]
fn ctrl_enter_over_several_cells_still_fills_them(cx: &mut TestAppContext) {
    let mut app = open_filled(cx);
    app.select("A2:B2");
    app.press("f2");
    app.press("ctrl-enter");
    assert_eq!([app.input("A2"), app.input("B2")], ["2", "2"]);
    assert_eq!(shown(&mut app), ["#SPILL!", "2", ""]);
}

#[gpui_kit::test]
fn a_text_put_back_as_it_was_leaves_a_cell_an_array_fills(cx: &mut TestAppContext) {
    leaves_the_array(&mut open_filled(cx), &["7", "backspace", "enter"]);
}

#[gpui_kit::test]
fn leaving_the_workbook_without_a_change_leaves_the_array(cx: &mut TestAppContext) {
    let mut app = open_filled(cx);
    app.select("A2");
    app.press("f2");
    app.update_in(|workspace, window, cx| workspace.commit_edit_text(window, cx));
    assert!(!is_editing(&mut app));
    assert_eq!(shown(&mut app), ["1", "2", "3"]);
    assert!(!is_dirty(&mut app));
}

#[gpui_kit::test]
fn a_changed_text_is_written_over_a_cell_an_array_fills(cx: &mut TestAppContext) {
    let mut app = open_filled(cx);
    app.select("A2");
    app.press("f2");
    app.type_text("5");
    app.press("enter");
    assert_eq!(shown(&mut app), ["#SPILL!", "25", ""]);
    app.undo();
    assert_eq!(shown(&mut app), ["1", "2", "3"]);
}

#[gpui_kit::test]
fn typing_the_value_on_show_still_writes_it(cx: &mut TestAppContext) {
    let mut app = open_filled(cx);
    app.select("A2");
    app.type_text("2");
    app.press("enter");
    assert_eq!(shown(&mut app), ["#SPILL!", "2", ""]);
}

// Excel enters it again: that is how a number kept as text becomes a number.
#[gpui_kit::test]
fn enter_without_a_change_still_enters_an_ordinary_cell(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "7").unwrap();
    let mut app = Harness::open(cx, book);
    let before = steps(&mut app);
    app.select("A1");
    app.press("f2");
    app.press("enter");
    assert_eq!(app.input("A1"), "7");
    assert_eq!(steps(&mut app), before + 1);
}
