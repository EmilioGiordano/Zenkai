use gpui_kit::{FocusHandle, Focusable as _, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::fill_series::Session;
use super::harness::Harness;
use crate::actions;
use crate::focus_ring::InputMode;

const SHEET: SheetId = SheetId(0);
const DIALOG: &str = "fill-series-dialog";

fn numbers() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = ["1", "2", ""].iter().map(|n| vec![n.to_string()]).collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn dialog_handles(app: &mut Harness<'_>) -> Vec<FocusHandle> {
    app.update(|workspace, cx| match &workspace.fill_series {
        Session::Entry(dialog) => vec![
            dialog.axis_focus.clone(),
            dialog.kind_focus.clone(),
            dialog.unit_focus.clone(),
            dialog.cancel_focus.clone(),
            dialog.ok_focus.clone(),
            dialog.focus.clone(),
            dialog.step.focus_handle(cx),
            dialog.stop.focus_handle(cx),
        ],
        _ => panic!("the Fill Series dialog is not open"),
    })
}

fn ringed(app: &mut Harness<'_>) -> usize {
    dialog_handles(app)
        .iter()
        .filter(|handle| app.keyboard_focus(handle))
        .count()
}

#[gpui_kit::test]
fn a_key_sets_keyboard_mode_a_mouse_press_sets_pointer_mode_and_a_move_changes_nothing(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    assert_eq!(app.input_mode(), InputMode::Pointer);

    app.move_mouse_to_center(DIALOG);
    assert_eq!(app.input_mode(), InputMode::Pointer);

    app.press("right");
    assert_eq!(
        app.input_mode(),
        InputMode::Keyboard,
        "a key a binding consumes still counts as keyboard use"
    );

    app.move_mouse_to_center(DIALOG);
    assert_eq!(
        app.input_mode(),
        InputMode::Keyboard,
        "moving the pointer does not hide the ring"
    );

    app.click_center(DIALOG);
    assert_eq!(
        app.input_mode(),
        InputMode::Pointer,
        "a press on a dialog that occludes the window still counts"
    );

    app.press("shift");
    assert_eq!(
        app.input_mode(),
        InputMode::Pointer,
        "a modifier alone is not keyboard use"
    );
}

#[gpui_kit::test]
fn a_handle_without_focus_has_no_ring_in_keyboard_mode(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    app.press("right");
    assert_eq!(app.input_mode(), InputMode::Keyboard);
    let unfocused = app.update(|_, cx| cx.focus_handle());
    assert!(!app.keyboard_focus(&unfocused));
}

#[gpui_kit::test]
fn fill_series_rings_the_focused_control_after_a_key_and_not_after_a_click(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    assert_eq!(
        ringed(&mut app),
        0,
        "a dialog opened with no key pressed shows no ring"
    );

    app.press("tab");
    assert_eq!(ringed(&mut app), 1, "Tab puts the ring on the next control");

    app.click_center(DIALOG);
    assert_eq!(ringed(&mut app), 0, "a click hides it");

    app.press("tab");
    assert_eq!(ringed(&mut app), 1, "the next key brings it back");
}
