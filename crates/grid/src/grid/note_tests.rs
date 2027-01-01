use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::{
    AppContext, Bounds, Entity, Pixels, Point, SharedString, TestAppContext, point, px, size,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

use super::edge_drag::Edge;
use super::{Axis, EditMode, Grid, HEADER_HEIGHT, Line, PaintDrag, ScrollDrag, SheetView};
use crate::layout::Layout;
use crate::scrollbar::THICKNESS;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn open(cx: &mut TestAppContext, view: SheetView, marks: &[&str]) -> Entity<Grid> {
    cx.update(gpui_kit::init);
    let grid = cx.new(|cx| Grid::new("notes".into(), cx));
    grid.update(cx, |grid, cx| {
        grid.bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(800.0), px(600.0)),
        };
        grid.reset(view, cx);
        let set: HashSet<CellPos> = marks.iter().map(|a1| pos(a1)).collect();
        grid.set_note_marks(set, cx);
    });
    grid
}

fn cell_center(grid: &Grid, a1: &str) -> Point<Pixels> {
    let at = pos(a1);
    let right = grid.col_right(at.col).unwrap();
    let bottom = grid.row_bottom(at.row).unwrap();
    point(
        px(right - grid.layout.col_width(at.col) / 2.0),
        px(bottom - grid.layout.row_height(at.row) / 2.0),
    )
}

#[gpui_kit::test]
fn note_at_pointer_finds_noted_cells_and_ignores_headers_scrollbars_and_unnoted_cells(
    cx: &mut TestAppContext,
) {
    let grid = open(cx, SheetView::default(), &["B2", "L2"]);
    grid.update(cx, |grid, _| {
        let on_b2 = cell_center(grid, "B2");
        let on_a1 = cell_center(grid, "A1");
        let on_col_header = point(on_b2.x, px(HEADER_HEIGHT / 2.0));
        let on_row_header = point(px(grid.row_header() / 2.0), on_b2.y);
        let on_corner = point(px(5.0), px(5.0));
        let on_scrollbar = point(px(800.0 - THICKNESS / 2.0), on_b2.y);
        let outside = point(px(900.0), px(700.0));

        assert_eq!(grid.note_at_pointer(on_b2), Some(pos("B2")));
        assert_eq!(grid.note_at_pointer(on_a1), None);
        assert_eq!(grid.note_at_pointer(on_col_header), None);
        assert_eq!(grid.note_at_pointer(on_row_header), None);
        assert_eq!(grid.note_at_pointer(on_corner), None);
        assert_eq!(grid.note_at_pointer(on_scrollbar), None);
        assert_eq!(grid.note_at_pointer(outside), None);
    });
}

#[gpui_kit::test]
fn note_at_pointer_returns_none_while_editing_dragging_or_hovering_controls(
    cx: &mut TestAppContext,
) {
    let grid = open(cx, SheetView::default(), &["B2"]);
    let on_b2 = grid.update(cx, |grid, _| cell_center(grid, "B2"));

    grid.update(cx, |grid, cx| {
        grid.begin_edit(pos("A1"), "x".to_string(), 1, EditMode::Edit, cx);
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.cancel_edit(cx);
        assert_eq!(grid.note_at_pointer(on_b2), Some(pos("B2")));

        grid.dragging = true;
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.dragging = false;

        grid.header_drag = Some(Line::Row(RowIdx::default()));
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.header_drag = None;

        grid.painting_drag = Some(PaintDrag::Cells);
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.painting_drag = None;

        grid.scroll_drag = Some(ScrollDrag {
            axis: Axis::Vertical,
            grab: 0.0,
        });
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.scroll_drag = None;

        grid.fill_target = Some(Range::single(pos("A1")));
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.fill_target = None;

        grid.resize_hover = Some(Edge::Column(ColIdx::default()));
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.resize_hover = None;

        grid.fill_hover = true;
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.fill_hover = false;

        grid.filter_hover = Some(ColIdx::default());
        assert_eq!(grid.note_at_pointer(on_b2), None);
        grid.filter_hover = None;

        assert_eq!(grid.note_at_pointer(on_b2), Some(pos("B2")));
    });
}

#[gpui_kit::test]
fn note_at_pointer_resolves_merged_areas_including_notes_not_on_the_first_cell(
    cx: &mut TestAppContext,
) {
    let view = SheetView {
        merges: vec![Range::parse_a1("B2:D3").unwrap()],
        ..SheetView::default()
    };
    let grid = open(cx, view, &["C3"]);
    grid.update(cx, |grid, cx| {
        for cell in ["B2", "C3", "D3"] {
            assert_eq!(
                grid.note_at_pointer(cell_center(grid, cell)),
                Some(pos("C3")),
                "hovering {cell} finds the inner note"
            );
        }
        assert_eq!(grid.note_at_pointer(cell_center(grid, "A1")), None);

        let both: HashSet<CellPos> = [pos("B2"), pos("C3")].into_iter().collect();
        grid.set_note_marks(both, cx);
        for cell in ["B2", "C3", "D3"] {
            assert_eq!(
                grid.note_at_pointer(cell_center(grid, cell)),
                Some(pos("B2")),
                "first cell note wins over inner note at {cell}"
            );
        }
    });
}

#[gpui_kit::test]
fn note_at_pointer_skips_hidden_lines_and_caches_active_description(cx: &mut TestAppContext) {
    let mut layout = Layout::default();
    layout.set_row_height(RowIdx::clamped(1), 0.0);
    let view = SheetView {
        layout: Arc::new(layout),
        ..SheetView::default()
    };
    let grid = open(cx, view, &["A2", "A3"]);
    grid.update(cx, |grid, cx| {
        assert_eq!(
            grid.note_at_pointer(cell_center(grid, "A3")),
            Some(pos("A3"))
        );
        let note: SharedString = "Note: Check the total of the month".to_string().into();
        grid.set_active_note_description(note.clone(), cx);
        assert_eq!(
            grid.active_description().as_ref(),
            "Note: Check the total of the month"
        );
        assert_eq!(grid.active_description().as_ptr(), note.as_ptr());

        grid.set_active_formula("=A1*2".into());
        assert_eq!(
            grid.active_description().as_ref(),
            "=A1*2, Note: Check the total of the month"
        );

        grid.set_active_note_description(SharedString::default(), cx);
        assert_eq!(grid.active_description().as_ref(), "=A1*2");
    });
}
