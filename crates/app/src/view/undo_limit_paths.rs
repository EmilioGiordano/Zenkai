use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::harness::Harness;
use crate::actions;
use crate::document::StepsLeft;

const COLUMN_B: &str = "B1:B1048576";

fn opened(cx: &mut TestAppContext) -> Harness<'_> {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SheetId(0), CellPos::default(), "file")
        .unwrap();
    // Opened from a file, a workbook has no step.
    book.undo().unwrap();
    book.redo().unwrap();
    Harness::open(cx, book)
}

// Only the newest step stays in the history from here on.
fn keep_one_step(app: &mut Harness<'_>) {
    app.update(|workspace, _| {
        let document = workspace.documents.active().unwrap();
        document.workbook_mut().unwrap().limit_undo_history(1);
    });
}

fn type_in(app: &mut Harness<'_>, a1: &str, text: &str) {
    app.select(a1);
    app.commit_to_selection(text);
}

fn steps_left(app: &mut Harness<'_>) -> StepsLeft {
    app.update(|workspace, _| workspace.steps_left())
}

fn is_dirty(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.documents.active().unwrap().dirty)
}

fn as_if_saved(app: &mut Harness<'_>) {
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().dirty = false);
}

#[gpui_kit::test]
fn undo_stops_at_the_oldest_step_kept_and_shows_as_disabled(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    keep_one_step(&mut app);
    type_in(&mut app, "A1", "one");
    type_in(&mut app, "A1", "two");
    let both = StepsLeft {
        undo: true,
        redo: false,
    };
    assert_eq!(steps_left(&mut app), both);
    let at_the_bottom = StepsLeft {
        undo: false,
        redo: true,
    };
    for _ in 0..3 {
        app.undo();
        assert_eq!(app.input("A1"), "one");
        assert_eq!(steps_left(&mut app), at_the_bottom);
    }
    app.dispatch(actions::Redo);
    assert_eq!(app.input("A1"), "two");
    assert_eq!(steps_left(&mut app), both);
}

#[gpui_kit::test]
fn undoing_all_that_is_left_never_says_saved_when_the_saved_point_was_dropped(
    cx: &mut TestAppContext,
) {
    let mut app = opened(cx);
    keep_one_step(&mut app);
    as_if_saved(&mut app);
    type_in(&mut app, "A1", "one");
    type_in(&mut app, "A1", "two");
    app.undo();
    app.undo();
    assert_eq!(app.input("A1"), "one");
    assert!(is_dirty(&mut app), "the file holds another value");
}

#[gpui_kit::test]
fn an_undo_with_no_step_left_leaves_a_saved_workbook_saved(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    keep_one_step(&mut app);
    type_in(&mut app, "A1", "one");
    type_in(&mut app, "A1", "two");
    app.undo();
    as_if_saved(&mut app);
    app.undo();
    assert!(!is_dirty(&mut app));
    app.dispatch(actions::Redo);
    assert!(is_dirty(&mut app));
}

#[gpui_kit::test]
fn an_undo_typed_right_after_an_edit_still_takes_it_back(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    keep_one_step(&mut app);
    type_in(&mut app, "A1", "one");
    app.undo();
    app.select(COLUMN_B);
    app.dispatch_unsettled(actions::InsertColumns);
    app.dispatch_unsettled(actions::Undo);
    app.settle();
    assert!(!steps_left(&mut app).undo);
    assert_eq!(app.input("A1"), "file");
}

#[gpui_kit::test]
fn undoing_an_insert_that_was_dropped_leaves_the_selection_alone(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    keep_one_step(&mut app);
    app.select_areas(&[COLUMN_B, "D1:D1048576"]);
    app.dispatch(actions::InsertColumns);
    type_in(&mut app, "A2", "after");
    let moved = [COLUMN_B, "E1:E1048576"];
    app.select_areas(&moved);
    let selected = app.update(|workspace, cx| workspace.selected_areas(cx));
    app.undo();
    app.undo();
    assert_eq!(app.input("A2"), "");
    assert!(!steps_left(&mut app).undo);
    let after = app.update(|workspace, cx| workspace.selected_areas(cx));
    assert_eq!(after, selected);
}
