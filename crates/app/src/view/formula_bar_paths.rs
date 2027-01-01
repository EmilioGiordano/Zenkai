use gpui_kit::{TestAppContext, point, px};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;

type Leave = fn(&mut Harness<'_>);

const LINES: &str = "one\ntwo\r\nthree";

fn lines_in_a1() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), LINES)
        .unwrap();
    book
}

fn open_bar(app: &mut Harness<'_>) {
    app.select("A1");
    app.update_in_window(|workspace, window, cx| workspace.open_formula_bar(window, cx));
}

fn is_editing_in_the_cell(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, cx| {
        workspace.formula_bar.is_none() && workspace.grid.read(cx).editor().is_some()
    })
}

fn is_editing(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, cx| {
        workspace.formula_bar.is_some() || workspace.grid.read(cx).editor().is_some()
    })
}

fn has_changes(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| {
        let document = workspace.documents.active().expect("a workbook is open");
        document.dirty
    })
}

#[gpui_kit::test]
fn leaving_the_bar_with_nothing_typed_keeps_the_lines_of_the_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lines_in_a1());
    let before = app.input("A1");
    assert_eq!(before.lines().count(), 3, "{before:?}");
    let ways: [(&str, Leave); 5] = [
        ("Enter", |app| app.press("enter")),
        ("F6", |app| app.press("f6")),
        ("Esc", |app| app.press("escape")),
        ("a click on another cell", |app| app.click_center("grid")),
        ("what a save does first", |app| {
            app.update_in_window(|workspace, window, cx| {
                workspace.enter_typed_text(window, cx);
            });
        }),
    ];
    for (way, leave) in ways {
        open_bar(&mut app);
        assert!(is_editing(&mut app), "{way}");
        leave(&mut app);
        assert!(!is_editing(&mut app), "{way}");
        assert_eq!(app.input("A1"), before, "{way}");
        assert!(!has_changes(&mut app), "{way}");
    }
}

#[gpui_kit::test]
fn typing_in_the_bar_of_a_cell_with_lines_keeps_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lines_in_a1());
    let before = app.input("A1");
    open_bar(&mut app);
    assert!(is_editing_in_the_cell(&mut app));
    app.type_text("x");
    app.press("enter");
    assert_eq!(app.input("A1"), "one\ntwo\nthreex");
    app.undo();
    assert_eq!(app.input("A1"), before);
}

#[gpui_kit::test]
fn a_key_on_the_idle_bar_of_a_cell_with_lines_is_typed_after_them(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lines_in_a1());
    app.select("A1");
    app.update_in_window(|workspace, window, cx| {
        let bar = workspace.panes.formula_input.clone();
        window.focus(&bar, cx);
    });
    app.type_text("xy");
    assert!(is_editing_in_the_cell(&mut app));
    app.press("enter");
    assert_eq!(app.input("A1"), "one\ntwo\nthreexy");
}

#[gpui_kit::test]
fn a_cell_of_one_line_is_edited_in_the_bar(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), "one")
        .unwrap();
    let mut app = Harness::open(cx, book);
    open_bar(&mut app);
    assert!(app.update(|workspace, _| workspace.formula_bar.is_some()));
    app.press("end");
    app.type_text("x");
    app.press("enter");
    assert_eq!(app.input("A1"), "onex");
}

#[gpui_kit::test]
fn a_click_on_the_bar_edits_a_cell_with_lines_where_it_is_seen(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lines_in_a1());
    app.select("A1");
    let is_seen = |app: &mut Harness<'_>| {
        app.update(|workspace, cx| workspace.grid.read(cx).is_on_screen(CellPos::default()))
    };
    app.wheel_down_over("grid", 100.0);
    assert!(!is_seen(&mut app));
    app.click_center("formula-content");
    assert!(is_editing_in_the_cell(&mut app));
    assert!(is_seen(&mut app));
    app.type_text("x");
    app.press("enter");
    assert_eq!(app.input("A1"), "one\ntwo\nthreex");
}

#[gpui_kit::test]
fn the_bar_keeps_what_was_already_typed_in_the_cell(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lines_in_a1());
    open_bar(&mut app);
    app.type_text("x");
    app.update_in_window(|workspace, window, cx| {
        let bar = workspace.panes.formula_input.clone();
        window.focus(&bar, cx);
    });
    app.type_text("y");
    app.press("enter");
    assert_eq!(app.input("A1"), "one\ntwo\nthreexy");
}

#[gpui_kit::test]
fn a_click_past_the_text_of_the_bar_puts_the_cursor_after_it(cx: &mut TestAppContext) {
    for text in ["plain", "=1+1", "señal"] {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SheetId(0), CellPos::default(), text)
            .unwrap();
        let mut app = Harness::open(cx, book);
        app.select("A1");
        app.click_center("formula-content");
        app.type_text("5");
        app.press("enter");
        assert_eq!(app.input("A1"), format!("{text}5"));
    }
}

// The test platform draws each letter 0.6 times as wide as the font is tall.
#[gpui_kit::test]
fn a_click_inside_the_text_of_the_bar_puts_the_cursor_at_the_nearest_letter(
    cx: &mut TestAppContext,
) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), "plain")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1");
    let bar = app.drawn_bounds("formula-content").unwrap();
    let text_left = bar.left() + px(9.0);
    let letter = px(14.0 * 0.6);
    for (letters, expected) in [(2.2, "pl5ain"), (2.8, "pla5in")] {
        app.click_at(point(text_left + letter * letters, bar.center().y));
        app.type_text("5");
        app.press("enter");
        assert_eq!(app.input("A1"), expected, "{letters}");
        app.undo();
        app.select("A1");
    }
}

#[gpui_kit::test]
fn a_click_before_the_text_of_the_bar_puts_the_cursor_in_front(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), "plain")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1");
    let bar = app.drawn_bounds("formula-content").unwrap();
    app.click_at(point(bar.left() + px(2.0), bar.center().y));
    app.type_text("5");
    app.press("enter");
    assert_eq!(app.input("A1"), "5plain");
}
