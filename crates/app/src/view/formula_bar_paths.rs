use gpui_kit::TestAppContext;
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
    assert!(app.update(|workspace, _| workspace.formula_bar.is_some()));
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
    let ways: [(&str, Leave); 3] = [
        ("Enter", |app| app.press("enter")),
        ("F6", |app| app.press("f6")),
        ("a click elsewhere or a save", |app| {
            app.update_in_window(|workspace, window, cx| {
                workspace.close_formula_bar(true, window, cx)
            })
        }),
    ];
    for (way, leave) in ways {
        open_bar(&mut app);
        leave(&mut app);
        assert!(
            app.update(|workspace, _| workspace.formula_bar.is_none()),
            "{way}"
        );
        assert_eq!(app.input("A1"), before, "{way}");
        assert!(!has_changes(&mut app), "{way}");
    }
}

#[gpui_kit::test]
fn text_typed_in_the_bar_of_a_cell_with_lines_is_entered(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, lines_in_a1());
    let before = app.input("A1");
    open_bar(&mut app);
    app.update_in_window(|workspace, window, cx| {
        let bar = workspace.formula_bar.as_ref().expect("the bar is open");
        bar.input
            .update(cx, |input, cx| input.set_value("four", window, cx));
    });
    app.press("enter");
    assert_eq!(app.input("A1"), "four");
    app.undo();
    assert_eq!(app.input("A1"), before);
}
