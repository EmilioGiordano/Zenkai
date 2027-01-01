use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zenkai_types::{CellPos, CellStyle, ValueKind};

use super::{Direction, EditMode, Grid, GridCell, SheetView};

fn a1() -> CellPos {
    CellPos::parse_a1("A1").unwrap()
}

fn open(cx: &mut TestAppContext) -> (Entity<Grid>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (grid, cx) = cx.add_window_view(|_, cx| Grid::new("editor".into(), cx));
    grid.update(cx, |grid, cx| grid.reset(SheetView::default(), cx));
    (grid, cx)
}

fn edit(grid: &Entity<Grid>, cx: &mut VisualTestContext, text: &str, caret: usize) {
    grid.update(cx, |grid, cx| {
        grid.begin_edit(a1(), text.to_string(), caret, EditMode::Edit, cx);
    });
}

fn navigate(grid: &Entity<Grid>, cx: &mut VisualTestContext, direction: Direction) -> usize {
    grid.update(cx, |grid, cx| {
        grid.navigate(direction, false, cx);
        grid.editor().unwrap().caret
    })
}

fn paints(grid: &Entity<Grid>, cx: &mut VisualTestContext) -> bool {
    grid.update(cx, |grid, cx| {
        grid.last_paint.set(Duration::ZERO);
        cx.notify();
    });
    cx.run_until_parked();
    grid.update(cx, |grid, _| grid.last_paint() > Duration::ZERO)
}

#[gpui_kit::test]
fn up_and_down_move_between_the_lines_of_the_edited_cell(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    edit(&grid, cx, "one\ntwo\nthree", 5);
    assert_eq!(navigate(&grid, cx, Direction::Down), 9);
    assert_eq!(navigate(&grid, cx, Direction::Down), 9);
    assert_eq!(navigate(&grid, cx, Direction::Up), 5);
    assert_eq!(navigate(&grid, cx, Direction::Up), 1);
    assert_eq!(navigate(&grid, cx, Direction::Up), 1);
    grid.update(cx, |grid, _| {
        assert_eq!(grid.selection.active, a1());
        assert_eq!(grid.editor().unwrap().text, "one\ntwo\nthree");
    });
}

#[gpui_kit::test]
fn a_cell_with_line_breaks_and_no_wrap_is_painted(cx: &mut TestAppContext) {
    let (grid, cx) = open(cx);
    let cell = GridCell {
        text: "one\ntwo\r\nthree".into(),
        kind: ValueKind::Text,
        style: CellStyle::default(),
        number_as_text: false,
    };
    grid.update(cx, |grid, cx| {
        grid.replace_cells(HashMap::from([(a1(), cell)]), cx);
    });
    assert!(paints(&grid, cx));
}

#[gpui_kit::test]
fn an_edited_cell_with_thousands_of_lines_is_painted_with_the_caret_anywhere(
    cx: &mut TestAppContext,
) {
    let (grid, cx) = open(cx);
    let text = "line\n".repeat(5_000);
    for caret in [0, text.len() / 2, text.len()] {
        edit(&grid, cx, &text, caret);
        assert!(paints(&grid, cx), "{caret}");
    }
}
