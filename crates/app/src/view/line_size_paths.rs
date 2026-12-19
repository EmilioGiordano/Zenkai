use gpui_kit::{Pixels, Point, TestAppContext, point, px};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT, SheetId};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const B_C_AND_F: [&str; 2] = ["B1:C1048576", "F1:F1048576"];
const ROWS_2_3_AND_6: [&str; 2] = ["A2:XFD3", "A6:XFD6"];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn column(name: &str) -> zenkai_types::ColIdx {
    at(&format!("{name}1")).col
}

fn width(app: &mut Harness<'_>, name: &str) -> f32 {
    let col = column(name);
    app.with_workbook(|workbook, sheet| {
        let sizes = workbook.sizes(sheet);
        sizes
            .columns
            .iter()
            .find(|span| span.first <= col && col <= span.last)
            .map(|span| span.width)
            .unwrap_or(sizes.default_column_width.unwrap_or(DEFAULT_COL_WIDTH))
    })
}

fn height(app: &mut Harness<'_>, number: u32) -> f32 {
    let row = at(&format!("A{number}")).row;
    app.with_workbook(|workbook, sheet| {
        let sizes = workbook.sizes(sheet);
        sizes
            .rows
            .iter()
            .find(|(entry, _)| *entry == row)
            .map(|(_, height)| *height)
            .unwrap_or(sizes.default_row_height.unwrap_or(DEFAULT_ROW_HEIGHT))
    })
}

fn widths(app: &mut Harness<'_>, names: &str) -> Vec<f32> {
    names
        .chars()
        .map(|name| width(app, &name.to_string()))
        .collect()
}

fn shown_width(app: &mut Harness<'_>, name: &str) -> f32 {
    let col = column(name);
    app.update(|workspace, cx| workspace.grid.read(cx).layout().col_width(col))
}

fn shown_height(app: &mut Harness<'_>, number: u32) -> f32 {
    let row = at(&format!("A{number}")).row;
    app.update(|workspace, cx| workspace.grid.read(cx).layout().row_height(row))
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn moved(from: Point<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    point(from.x + px(x), from.y + px(y))
}

fn drag(app: &mut Harness<'_>, from: Point<Pixels>, to: Point<Pixels>) {
    app.mouse_press_at(from, 1);
    app.mouse_drag_to(to);
    app.mouse_release_at(to, 1);
}

fn dialog_texts(app: &mut Harness<'_>) -> [String; 3] {
    app.update(|workspace, cx| workspace.size_dialog_texts(cx))
        .expect("the dialog is open")
}

#[gpui_kit::test]
fn dragging_a_border_of_several_selected_columns_sizes_them_all_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&B_C_AND_F);
    let depth = undo_depth(&mut app);
    let border = app.column_border("C");
    let to = moved(border, 32.0, 0.0);
    app.mouse_press_at(border, 1);
    app.mouse_drag_to(to);
    assert_eq!(
        shown_width(&mut app, "C"),
        96.0,
        "the dragged column follows"
    );
    assert_eq!(
        shown_width(&mut app, "B"),
        64.0,
        "the others wait for the release"
    );
    assert!(app.drawn_bounds("size-tip").is_some(), "the tip shows");
    app.mouse_release_at(to, 1);
    assert!(app.drawn_bounds("size-tip").is_none(), "the tip goes");
    assert_eq!(widths(&mut app, "BCDEF"), [96.0, 96.0, 64.0, 64.0, 96.0]);
    assert_eq!(shown_width(&mut app, "F"), 96.0);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(widths(&mut app, "BCF"), [64.0, 64.0, 64.0]);
}

#[gpui_kit::test]
fn dragging_a_border_of_several_selected_rows_sizes_them_all_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&ROWS_2_3_AND_6);
    let depth = undo_depth(&mut app);
    let border = app.row_border(3);
    drag(&mut app, border, moved(border, 0.0, 20.0));
    let heights: Vec<f32> = [2, 3, 4, 6].map(|row| height(&mut app, row)).to_vec();
    assert_eq!(heights, [40.0, 40.0, 20.0, 40.0]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(height(&mut app, 6), 20.0);
}

#[gpui_kit::test]
fn a_drag_on_a_line_outside_the_selected_lines_sizes_that_line_alone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&B_C_AND_F);
    let border = app.column_border("D");
    drag(&mut app, border, moved(border, 20.0, 0.0));
    assert_eq!(widths(&mut app, "BCDF"), [64.0, 64.0, 84.0, 64.0]);
    app.select_areas(&["B2:C4", "F2:F4"]);
    let border = app.column_border("C");
    drag(&mut app, border, moved(border, 10.0, 0.0));
    assert_eq!(
        widths(&mut app, "BCF"),
        [64.0, 74.0, 64.0],
        "cells are not lines"
    );
}

#[gpui_kit::test]
fn a_drag_past_the_minimum_stops_there_for_every_selected_line(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&B_C_AND_F);
    let border = app.column_border("C");
    drag(&mut app, border, moved(border, -200.0, 0.0));
    assert_eq!(widths(&mut app, "BCF"), [8.0, 8.0, 8.0]);
    app.select_areas(&ROWS_2_3_AND_6);
    let border = app.row_border(3);
    drag(&mut app, border, moved(border, 0.0, -70.0));
    let heights: Vec<f32> = [2, 3, 6].map(|row| height(&mut app, row)).to_vec();
    assert_eq!(heights, [4.0, 4.0, 4.0]);
}

#[gpui_kit::test]
fn a_drag_in_a_read_only_workbook_is_refused_and_the_line_goes_back(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
    app.select_areas(&ROWS_2_3_AND_6);
    let border = app.row_border(3);
    drag(&mut app, border, moved(border, 0.0, 25.0));
    assert!(
        app.notice_texts()
            .contains(&t!("notice.read_only_refused").to_string())
    );
    assert_eq!(shown_height(&mut app, 3), 20.0, "the dragged row goes back");
    assert_eq!(height(&mut app, 3), 20.0);
    assert_eq!(height(&mut app, 6), 20.0);
}

#[gpui_kit::test]
fn a_drag_while_editing_is_blocked_writes_nothing_and_the_column_goes_back(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&B_C_AND_F);
    let depth = undo_depth(&mut app);
    let prompt = app.update(|workspace, _| workspace.prompts.open());
    let border = app.column_border("C");
    drag(&mut app, border, moved(border, 30.0, 0.0));
    drop(prompt);
    assert_eq!(widths(&mut app, "BCF"), [64.0, 64.0, 64.0]);
    assert_eq!(undo_depth(&mut app), depth);
    assert_eq!(
        shown_width(&mut app, "C"),
        64.0,
        "the dragged column goes back"
    );
}

#[gpui_kit::test]
fn a_double_click_in_a_read_only_workbook_fits_nothing(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("B2"), "a long piece of text")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.update(|workspace, _| {
        if let Some(document) = workspace.documents.active_mut() {
            document.read_only = true;
        }
    });
    app.select_areas(&B_C_AND_F);
    let depth = undo_depth(&mut app);
    let border = app.column_border("C");
    app.mouse_press_at(border, 1);
    app.mouse_release_at(border, 1);
    app.mouse_press_at(border, 2);
    app.mouse_release_at(border, 2);
    assert!(
        app.notice_texts()
            .contains(&t!("notice.read_only_refused").to_string())
    );
    assert_eq!(widths(&mut app, "BCF"), [64.0, 64.0, 64.0]);
    assert_eq!(undo_depth(&mut app), depth);
}

#[gpui_kit::test]
fn a_double_click_on_a_selected_border_fits_every_selected_column_in_one_undo_step(
    cx: &mut TestAppContext,
) {
    let mut book = Workbook::new_empty().unwrap();
    for cell in ["B2", "F2"] {
        book.set_input(SHEET, at(cell), "a long piece of text")
            .unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select_areas(&B_C_AND_F);
    let depth = undo_depth(&mut app);
    let border = app.column_border("C");
    app.mouse_press_at(border, 1);
    app.mouse_release_at(border, 1);
    app.mouse_press_at(border, 2);
    app.mouse_release_at(border, 2);
    let fitted = widths(&mut app, "BF");
    assert!(fitted.iter().all(|width| *width > 64.0), "{fitted:?}");
    assert_eq!(width(&mut app, "D"), 64.0);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(widths(&mut app, "BF"), [64.0, 64.0]);
}

#[gpui_kit::test]
fn column_width_over_several_areas_prefills_their_shared_width_and_applies_to_all(
    cx: &mut TestAppContext,
) {
    let mut book = Workbook::new_empty().unwrap();
    for name in ["B", "C", "F"] {
        book.set_column_width(SHEET, column(name), 96.0).unwrap();
    }
    let mut app = Harness::open(cx, book);
    app.select_areas(&B_C_AND_F);
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ColumnWidth);
    let [scope, field, _] = dialog_texts(&mut app);
    assert_eq!(scope, "Applies to columns B:C, F");
    assert_eq!(field, "13");
    app.type_text("20");
    app.press("enter");
    assert_eq!(widths(&mut app, "BCDF"), [145.0, 145.0, 64.0, 145.0]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(widths(&mut app, "BCF"), [96.0, 96.0, 96.0]);
}

#[gpui_kit::test]
fn column_width_over_areas_of_different_widths_prefills_nothing(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_column_width(SHEET, column("C"), 96.0).unwrap();
    let mut app = Harness::open(cx, book);
    app.select_areas(&B_C_AND_F);
    let depth = undo_depth(&mut app);
    app.dispatch(actions::ColumnWidth);
    let [scope, field, _] = dialog_texts(&mut app);
    assert_eq!(scope, "Applies to columns B:C, F. Widths differ.");
    assert_eq!(field, "");
    app.type_text("10");
    app.press("enter");
    assert_eq!(widths(&mut app, "BCF"), [75.0, 75.0, 75.0]);
    assert_eq!(undo_depth(&mut app), depth + 1);
}

#[gpui_kit::test]
fn row_height_zero_over_several_areas_hides_them_all_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&ROWS_2_3_AND_6);
    let depth = undo_depth(&mut app);
    app.dispatch(actions::RowHeight);
    let [scope, field, _] = dialog_texts(&mut app);
    assert_eq!(scope, "Applies to rows 2:3, 6");
    assert_eq!(field, "15");
    app.type_text("0");
    let [_, _, slot] = dialog_texts(&mut app);
    assert_eq!(
        slot,
        "Hides the selected rows. To see them again, use Unhide rows."
    );
    app.press("enter");
    let heights: Vec<f32> = [2, 3, 4, 6].map(|row| height(&mut app, row)).to_vec();
    assert_eq!(heights, [0.0, 0.0, 20.0, 0.0]);
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(height(&mut app, 6), 20.0);
}

#[gpui_kit::test]
fn the_scope_names_two_runs_and_counts_the_rest(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select_areas(&[
        "B1:C1048576",
        "F1:F1048576",
        "H1:H1048576",
        "J1:K1048576",
        "M1:M1048576",
    ]);
    app.dispatch(actions::ColumnWidth);
    let [scope, _, _] = dialog_texts(&mut app);
    assert_eq!(scope, "Applies to columns B:C, F, +3 more");
    app.press("escape");
    app.select_areas(&["B1:B1048576", "A3:XFD3"]);
    app.dispatch(actions::ColumnWidth);
    let [scope, _, _] = dialog_texts(&mut app);
    assert_eq!(
        scope, "Applies to all columns",
        "a whole row touches every column"
    );
}
