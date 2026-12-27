use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;

// A1 is a formula that gives 2, A2 is empty, B1:B2 hold 3 and 6, and F1 holds 9.
fn opened(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, input) in [("A1", "=1+1"), ("B1", "3"), ("B2", "6"), ("F1", "9")] {
        let pos = CellPos::parse_a1(cell).unwrap();
        book.set_input(SheetId(0), pos, input).unwrap();
    }
    Harness::open(cx, book)
}

fn pasted_with(app: &mut Harness, source: &str, target: &str, keys: &[&str]) {
    app.select(source);
    app.dispatch(actions::Copy);
    app.select(target);
    app.dispatch(actions::PasteSpecial);
    for key in keys {
        app.press(key);
    }
    app.press("enter");
}

#[gpui_kit::test]
fn a_letter_picks_what_paste_special_pastes(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    pasted_with(&mut app, "A1", "D1", &["v"]);
    assert_eq!(app.input("D1"), "2");
    pasted_with(&mut app, "A1", "D2", &["v", "f"]);
    assert_eq!(app.input("D2"), "=1+1");
    pasted_with(&mut app, "A1", "D5", &["alt-v"]);
    assert_eq!(app.input("D5"), "=1+1");
    pasted_with(&mut app, "A1", "D3", &["t"]);
    assert_eq!(app.input("D3"), "");
    pasted_with(&mut app, "A1", "D4", &["t", "a"]);
    assert_eq!(app.input("D4"), "=1+1");
}

#[gpui_kit::test]
fn a_letter_picks_the_operation_of_paste_special(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    for (letter, result) in [("d", "9"), ("s", "3"), ("m", "18"), ("i", "2")] {
        pasted_with(&mut app, "B1", "B2", &["v", letter]);
        assert_eq!(app.input("B2"), result, "{letter}");
        app.undo();
    }
    pasted_with(&mut app, "B1", "B2", &["d", "o"]);
    assert_eq!(app.input("B2"), "3");
}

#[gpui_kit::test]
fn a_letter_turns_the_checks_of_paste_special_on_and_off(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    pasted_with(&mut app, "B1:B2", "D1", &["e"]);
    assert_eq!([app.input("D1"), app.input("E1")], ["3", "6"]);
    pasted_with(&mut app, "A2:B2", "F1", &["b"]);
    assert_eq!([app.input("F1"), app.input("G1")], ["9", "6"]);
    pasted_with(&mut app, "A2:B2", "F1", &["b", "b"]);
    assert_eq!([app.input("F1"), app.input("G1")], ["", "6"]);
}

#[gpui_kit::test]
fn after_a_cut_the_letters_change_nothing(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    app.select("A1");
    app.dispatch(actions::Cut);
    app.select("D1");
    app.dispatch(actions::PasteSpecial);
    for key in ["v", "d", "b", "e", "enter"] {
        app.press(key);
    }
    assert_eq!([app.input("A1"), app.input("D1")], ["", "=1+1"]);
}
