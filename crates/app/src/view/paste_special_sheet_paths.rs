use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Operation, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions::{
    ApplyPasteSpecial, ClosePasteSpecialWarning, ConfirmPasteSpecialWarning, Copy, NewSheet,
    NextSheet, PasteSpecial,
};

const FIRST: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);

fn at(cell: &str) -> CellPos {
    CellPos::parse_a1(cell).unwrap()
}

// A1 of the first sheet, a zero, is copied and Paste Special is open over its C1, a 5.
fn dialog_open(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    for (sheet, cell, input) in [(FIRST, "A1", "0"), (FIRST, "C1", "5"), (SECOND, "A1", "7")] {
        book.set_input(sheet, at(cell), input).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.dispatch(Copy);
    app.select("C1");
    app.dispatch(PasteSpecial);
    assert!(is_open(&mut app));
    app
}

// The same with the warning that C1 would become #DIV/0! in its place.
fn warning_open(cx: &mut TestAppContext) -> Harness<'_> {
    let mut app = dialog_open(cx);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special_operation(Operation::Divide, window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert!(warns(&mut app));
    app
}

fn is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.paste_special.is_some())
}

fn warns(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.paste_run.is_some())
}

fn shown_sheet(app: &mut Harness<'_>) -> Option<SheetId> {
    app.update(|workspace, _| workspace.active_sheet())
}

fn assert_nothing_pasted(app: &mut Harness<'_>, depth: usize) {
    let (cells, now) = app.with_workbook(|book, _| {
        let cells = [(FIRST, "C1"), (SECOND, "A1"), (SECOND, "C1")]
            .map(|(sheet, cell)| book.input(sheet, at(cell)));
        (cells, book.undo_depth())
    });
    assert_eq!(cells, ["5", "7", ""]);
    assert_eq!(now, depth);
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|book, _| book.undo_depth())
}

#[gpui_kit::test]
fn paste_special_closes_when_another_sheet_is_shown(cx: &mut TestAppContext) {
    let mut app = dialog_open(cx);
    let depth = undo_depth(&mut app);
    app.dispatch(NextSheet);
    assert_eq!(shown_sheet(&mut app), Some(SECOND));
    assert!(!is_open(&mut app));
    app.dispatch(ApplyPasteSpecial);
    assert_nothing_pasted(&mut app, depth);
}

#[gpui_kit::test]
fn paste_special_closes_when_a_new_sheet_takes_the_screen(cx: &mut TestAppContext) {
    let mut app = dialog_open(cx);
    app.dispatch(NewSheet);
    let depth = undo_depth(&mut app);
    assert_ne!(shown_sheet(&mut app), Some(FIRST));
    assert!(!is_open(&mut app));
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn the_warning_of_paste_special_does_not_come_back_on_another_sheet(cx: &mut TestAppContext) {
    let mut app = warning_open(cx);
    let depth = undo_depth(&mut app);
    app.dispatch(NextSheet);
    assert!(!warns(&mut app));
    app.dispatch(ConfirmPasteSpecialWarning);
    app.dispatch(ClosePasteSpecialWarning);
    assert!(!is_open(&mut app));
    app.dispatch(ApplyPasteSpecial);
    assert_nothing_pasted(&mut app, depth);
}

#[gpui_kit::test]
fn a_cancelled_warning_brings_paste_special_back_where_it_was(cx: &mut TestAppContext) {
    let mut app = warning_open(cx);
    app.dispatch(ClosePasteSpecialWarning);
    assert!(is_open(&mut app));
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special_operation(Operation::Add, window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert!(!is_open(&mut app) && !warns(&mut app));
    assert_eq!(app.input("C1"), "5");
}
