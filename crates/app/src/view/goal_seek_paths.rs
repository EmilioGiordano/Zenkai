use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::goal_seek::Session;
use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1 holds 2 and B1 triples it, so B1 reaches 12 when A1 is 4.
fn tripled() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "2").unwrap();
    book.set_input(SHEET, at("B1"), "=A1*3").unwrap();
    book
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn shown(app: &mut Harness<'_>, a1: &str) -> String {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, at(a1)).text)
}

fn in_status(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| matches!(workspace.goal_seek, Session::Status(_)))
}

fn is_idle(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| matches!(workspace.goal_seek, Session::Idle))
}

fn type_into_entry(app: &mut Harness<'_>, to: &str, by: &str) {
    app.update_in(|workspace, window, cx| {
        let Session::Entry(entry) = &workspace.goal_seek else {
            panic!("the Goal Seek dialog is open");
        };
        let (to, by) = (to.to_string(), by.to_string());
        entry
            .to
            .update(cx, |state, cx| state.set_value(to, window, cx));
        entry
            .by
            .update(cx, |state, cx| state.set_value(by, window, cx));
    });
}

// Opens Goal Seek on B1 and runs it until the status dialog shows.
fn solve_b1_to_twelve(app: &mut Harness<'_>) {
    app.select("B1");
    app.dispatch(actions::GoalSeek);
    type_into_entry(app, "12", "A1");
    app.dispatch(actions::ApplyGoalSeek);
    assert!(in_status(app), "the status dialog is showing");
}

fn solved(app: &mut Harness<'_>) -> bool {
    let input: f64 = app.input("A1").parse().unwrap();
    (input - 4.0).abs() < 1e-6 && shown(app, "B1") == "12"
}

#[gpui_kit::test]
fn the_sheet_shows_the_solution_while_the_status_dialog_is_open(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    solve_b1_to_twelve(&mut app);
    assert!(solved(&mut app), "A1 is {}", app.input("A1"));
}

#[gpui_kit::test]
fn cancel_puts_the_old_values_back_and_leaves_nothing_in_the_history(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::CloseGoalSeek);
    assert!(is_idle(&mut app));
    assert_eq!(app.input("A1"), "2");
    assert_eq!(shown(&mut app, "B1"), "6");
    assert_eq!(undo_depth(&mut app), depth, "the history is as it was");
}

#[gpui_kit::test]
fn cancel_leaves_a_clean_document_unmodified(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::CloseGoalSeek);
    let dirty = app.update(|workspace, _| workspace.documents.active().is_some_and(|d| d.dirty));
    assert!(!dirty);
}

#[gpui_kit::test]
fn ok_keeps_the_solution_as_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, tripled());
    let depth = undo_depth(&mut app);
    solve_b1_to_twelve(&mut app);
    app.dispatch(actions::KeepGoalSeek);
    assert!(is_idle(&mut app));
    assert!(solved(&mut app));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(app.input("A1"), "2");
    assert_eq!(shown(&mut app, "B1"), "6");
}
