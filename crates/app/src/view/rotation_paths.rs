use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{
    CellPos, DEFAULT_ROW_HEIGHT, LineSize, Range, Rotation, RowIdx, SheetId, StyleChange,
};

use super::harness::Harness;
use crate::actions;
use crate::toolbar::more_menu::{OrientationEntry, orientation_entries};

const SHEET: SheetId = SheetId(0);

fn two_columns() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (0..2)
        .map(|_| vec!["a".to_string(), "b".to_string()])
        .collect();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn rotation_of(app: &mut Harness<'_>, a1: &str) -> Rotation {
    app.with_workbook(|workbook, sheet| {
        workbook
            .cell(sheet, CellPos::parse_a1(a1).unwrap())
            .style
            .rotation
    })
}

fn checked_action(rotation: Rotation) -> Option<&'static str> {
    orientation_entries(rotation)
        .into_iter()
        .find_map(|entry| match entry {
            OrientationEntry::Row(text, action) if text.starts_with("✓ ") => Some(action.name()),
            _ => None,
        })
}

fn assert_toggles<A: Action + Clone>(cx: &mut TestAppContext, action: A, chosen: Rotation) {
    let mut app = Harness::open(cx, two_columns());
    app.select("A1:A2");
    app.dispatch(action.clone());
    assert_eq!(rotation_of(&mut app, "A1"), chosen, "{}", action.name());
    assert_eq!(rotation_of(&mut app, "A2"), chosen, "{}", action.name());
    assert_eq!(
        checked_action(chosen),
        Some(action.name()),
        "the menu checks the row of the action that set the rotation"
    );
    app.dispatch(action.clone());
    assert_eq!(
        rotation_of(&mut app, "A1"),
        Rotation::Off,
        "{}",
        action.name()
    );
    assert_eq!(
        rotation_of(&mut app, "A2"),
        Rotation::Off,
        "{}",
        action.name()
    );
    app.undo();
    assert_eq!(rotation_of(&mut app, "A1"), chosen, "{}", action.name());
}

#[gpui_kit::test]
fn counterclockwise_applies_45_degrees_and_choosing_it_again_turns_it_off(cx: &mut TestAppContext) {
    assert_toggles(cx, actions::RotateCCW, Rotation::Degrees(45));
}

#[gpui_kit::test]
fn clockwise_applies_minus_45_degrees_and_choosing_it_again_turns_it_off(cx: &mut TestAppContext) {
    assert_toggles(cx, actions::RotateCW, Rotation::Degrees(-45));
}

#[gpui_kit::test]
fn vertical_text_applies_stacked_and_choosing_it_again_turns_it_off(cx: &mut TestAppContext) {
    assert_toggles(cx, actions::RotateVerticalText, Rotation::Stacked);
}

#[gpui_kit::test]
fn rotate_up_applies_90_degrees_and_choosing_it_again_turns_it_off(cx: &mut TestAppContext) {
    assert_toggles(cx, actions::RotateUp, Rotation::Degrees(90));
}

#[gpui_kit::test]
fn rotate_down_applies_minus_90_degrees_and_choosing_it_again_turns_it_off(
    cx: &mut TestAppContext,
) {
    assert_toggles(cx, actions::RotateDown, Rotation::Degrees(-90));
}

#[gpui_kit::test]
fn a_mixed_selection_applies_the_preset_when_the_active_cell_is_flat(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select("A2");
    app.dispatch(actions::RotateVerticalText);
    app.select("A1:A2");
    assert_eq!(checked_action(rotation_of(&mut app, "A1")), None);
    app.dispatch(actions::RotateVerticalText);
    assert_eq!(rotation_of(&mut app, "A1"), Rotation::Stacked);
    assert_eq!(rotation_of(&mut app, "A2"), Rotation::Stacked);
}

#[gpui_kit::test]
fn f4_after_a_toggle_off_turns_another_range_off(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_columns());
    app.select("B1:B2");
    app.dispatch(actions::RotateVerticalText);
    app.select("A1:A2");
    app.dispatch(actions::RotateVerticalText);
    app.dispatch(actions::RotateVerticalText);
    assert_eq!(rotation_of(&mut app, "A1"), Rotation::Off);
    app.select("B1:B2");
    assert_eq!(rotation_of(&mut app, "B1"), Rotation::Stacked);
    app.press("f4");
    assert_eq!(rotation_of(&mut app, "B1"), Rotation::Off);
    assert_eq!(rotation_of(&mut app, "B2"), Rotation::Off);
}

fn header_row() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, CellPos::parse_a1("C1").unwrap(), "Quarterly revenue")
        .unwrap();
    book
}

fn first_row(app: &mut Harness<'_>) -> LineSize {
    app.with_workbook(|workbook, sheet| workbook.row_sizes(sheet, &[RowIdx::clamped(0)])[0])
}

#[gpui_kit::test]
fn turning_text_grows_a_default_height_row_and_undo_gives_the_height_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, header_row());
    app.select("C1");
    app.dispatch(actions::RotateCCW);
    let grown = first_row(&mut app);
    assert!(grown.pixels > DEFAULT_ROW_HEIGHT, "{grown:?}");
    app.undo();
    assert_eq!(rotation_of(&mut app, "C1"), Rotation::Off);
    assert_eq!(
        first_row(&mut app),
        LineSize {
            pixels: DEFAULT_ROW_HEIGHT,
            own: false
        }
    );
}

#[gpui_kit::test]
fn turning_text_never_changes_a_row_with_a_custom_height(cx: &mut TestAppContext) {
    let mut book = header_row();
    book.set_row_height(SHEET, RowIdx::clamped(0), 30.0)
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("C1");
    app.dispatch(actions::RotateCCW);
    assert_eq!(rotation_of(&mut app, "C1"), Rotation::Degrees(45));
    assert_eq!(
        first_row(&mut app),
        LineSize {
            pixels: 30.0,
            own: true
        }
    );
}

#[gpui_kit::test]
fn vertical_text_grows_the_row_one_line_per_character(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, header_row());
    app.select("C1");
    app.dispatch(actions::RotateVerticalText);
    let grown = first_row(&mut app);
    assert!(
        grown.pixels > DEFAULT_ROW_HEIGHT * 10.0,
        "17 characters stacked: {grown:?}"
    );
}

#[gpui_kit::test]
fn auto_fit_row_height_measures_rotated_text_and_undo_gives_the_height_back(
    cx: &mut TestAppContext,
) {
    let mut book = header_row();
    book.apply_style(
        SHEET,
        Range::single(CellPos::parse_a1("C1").unwrap()),
        StyleChange::Rotation(Rotation::Degrees(45)),
    )
    .unwrap();
    let mut app = Harness::open(cx, book);
    assert_eq!(first_row(&mut app).pixels, DEFAULT_ROW_HEIGHT);
    app.select("A1:XFD1");
    app.dispatch(actions::AutoFitRowHeight);
    let fitted = first_row(&mut app);
    assert!(fitted.pixels > DEFAULT_ROW_HEIGHT, "{fitted:?}");
    app.undo();
    assert_eq!(first_row(&mut app).pixels, DEFAULT_ROW_HEIGHT);
}

#[gpui_kit::test]
fn auto_fit_row_height_stops_at_the_tallest_row_excel_allows(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, CellPos::parse_a1("A1").unwrap(), &"x".repeat(2000))
        .unwrap();
    book.apply_style(
        SHEET,
        Range::single(CellPos::parse_a1("A1").unwrap()),
        StyleChange::Rotation(Rotation::Degrees(90)),
    )
    .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1:XFD1");
    app.dispatch(actions::AutoFitRowHeight);
    assert_eq!(first_row(&mut app).pixels, 546.0);
}
