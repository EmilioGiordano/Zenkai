use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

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

fn table() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = [["name", "n"], ["ana", "1"], ["bea", "2"], ["ana", "1"]]
        .iter()
        .map(|row| row.iter().map(|cell| cell.to_string()).collect())
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn with_a_hidden_sheet() -> Workbook {
    let mut book = table();
    let second = book.add_sheet().unwrap();
    book.hide_sheet(second).unwrap();
    book
}

// Opens a dialog with the pointer, then walks its Tab stops. At each stop the frame is drawn
// in Keyboard mode and again in Pointer mode with the same control focused: Pointer mode must
// ask for no ring at all, and Keyboard mode must ask for one at some stop.
fn walk_stops(app: &mut Harness<'_>, stops: usize) {
    let mut asked = 0;
    for stop in 0..stops {
        app.press("tab");
        asked += app.rings_drawn();
        app.set_input_mode(InputMode::Pointer);
        assert_eq!(
            app.rings_drawn(),
            0,
            "stop {stop} draws a ring in Pointer mode"
        );
    }
    assert!(asked > 0, "no stop drew a ring in Keyboard mode");
}

fn opened_by_the_pointer_walks_stops(
    cx: &mut TestAppContext,
    book: Workbook,
    selection: &str,
    open: impl FnOnce(&mut Harness<'_>),
) {
    let mut app = Harness::open(cx, book);
    app.select(selection);
    open(&mut app);
    assert_eq!(app.input_mode(), InputMode::Pointer);
    assert_eq!(
        app.rings_drawn(),
        0,
        "a dialog opened with no key has a ring"
    );
    walk_stops(&mut app, 10);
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
fn fill_series_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, numbers(), "A1:A3", |app| {
        app.dispatch(actions::FillSeries)
    });
}

#[gpui_kit::test]
fn goal_seek_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, numbers(), "A1", |app| app.dispatch(actions::GoalSeek));
}

#[gpui_kit::test]
fn paste_special_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, numbers(), "A1:A2", |app| {
        app.dispatch(actions::Copy);
        app.dispatch(actions::PasteSpecial);
    });
}

#[gpui_kit::test]
fn remove_duplicates_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1:B4", |app| {
        app.dispatch(actions::RemoveDuplicates)
    });
}

#[gpui_kit::test]
fn the_size_dialog_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1", |app| app.dispatch(actions::RowHeight));
}

#[gpui_kit::test]
fn format_cells_font_tab_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1", |app| {
        app.dispatch(actions::FormatCellsFont)
    });
}

#[gpui_kit::test]
fn format_cells_alignment_tab_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1", |app| {
        app.dispatch(actions::FormatCellsAlignment)
    });
}

#[gpui_kit::test]
fn the_format_cells_colour_card_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, table());
    app.select("A1");
    app.dispatch(actions::FormatCellsFont);
    app.dispatch(actions::OpenFormatColor);
    assert_eq!(
        app.rings_drawn(),
        0,
        "the card opened with no key has a ring"
    );
    let mut asked = 0;
    for key in ["right", "down", "right", "up", "left", "end", "home"] {
        app.press(key);
        asked += app.rings_drawn();
        app.set_input_mode(InputMode::Pointer);
        assert_eq!(
            app.rings_drawn(),
            0,
            "the card cursor rings after {key} and a click"
        );
    }
    assert!(asked > 0, "the card cursor never drew a ring after a key");
}

#[gpui_kit::test]
fn conditional_formatting_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, numbers(), "A1:A3", |app| {
        app.dispatch(actions::CondGreaterThan)
    });
}

#[gpui_kit::test]
fn unhide_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, with_a_hidden_sheet(), "A1", |app| {
        app.dispatch(actions::UnhideSheet)
    });
}

#[gpui_kit::test]
fn tab_color_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1", |app| app.dispatch(actions::TabColor));
}

#[gpui_kit::test]
fn text_to_columns_step_one_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1:A4", |app| {
        app.dispatch(actions::TextToColumns)
    });
}

#[gpui_kit::test]
fn text_to_columns_step_two_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1:A4", |app| {
        app.dispatch(actions::TextToColumns);
        app.dispatch(actions::TextToColumnsNext);
    });
}

#[gpui_kit::test]
fn text_to_columns_step_three_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    opened_by_the_pointer_walks_stops(cx, table(), "A1:A4", |app| {
        app.dispatch(actions::TextToColumns);
        app.dispatch(actions::TextToColumnsNext);
        app.dispatch(actions::TextToColumnsNext);
    });
}

#[gpui_kit::test]
fn the_filter_list_draws_its_ring_only_in_keyboard_mode(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, table());
    app.select("A1");
    app.dispatch(actions::ToggleAutoFilter);
    app.select("B1");
    app.press("alt-down");
    // The search box is a text field with a border, not a ring; the first menu item has one.
    app.press("shift-tab");
    assert!(
        app.rings_drawn() > 0,
        "the open list has no ring after a key"
    );
    app.set_input_mode(InputMode::Pointer);
    assert_eq!(app.rings_drawn(), 0);
    walk_stops(&mut app, 6);
}
