use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;
use zenkai_types::{CellPos, ColIdx, LineAxis, Range, RowIdx};

use super::{Grid, GridEvent, MIN_COLUMN_WIDTH, MIN_ROW_HEIGHT};
use crate::header_select::{spans_all_columns, spans_all_rows};

// What the app draws inside the size tip for the dragged axis and size in pixels; the grid
// only places it.
pub type SizeTip = Rc<dyn Fn(LineAxis, f32, &App) -> AnyElement>;

const TIP_OFFSET_X: f32 = 12.0;
const TIP_OFFSET_Y: f32 = 14.0;
// More than the widest tip needs, so a tip near the grid's edge flips before it is cut.
const TIP_ROOM_X: f32 = 220.0;
const TIP_ROOM_Y: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Column(ColIdx),
    Row(RowIdx),
}

impl Edge {
    pub(super) fn axis(self) -> LineAxis {
        match self {
            Edge::Column(_) => LineAxis::Column,
            Edge::Row(_) => LineAxis::Row,
        }
    }

    fn line(self) -> Range {
        match self {
            Edge::Column(col) => Range::new(
                CellPos::new(RowIdx::default(), col),
                CellPos::new(RowIdx::LAST, col),
            ),
            Edge::Row(row) => Range::new(
                CellPos::new(row, ColIdx::default()),
                CellPos::new(row, ColIdx::LAST),
            ),
        }
    }

    fn is_whole_line_area(self, area: &Range) -> bool {
        match self {
            Edge::Column(_) => spans_all_rows(area),
            Edge::Row(_) => spans_all_columns(area),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeDrag {
    pub(super) edge: Edge,
    pub(super) start: f32,
    pub(super) start_size: f32,
}

// A border drag released on a new size, which the dragged line already shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineResize {
    edge: Edge,
    from: f32,
    size: f32,
}

impl LineResize {
    pub fn axis(&self) -> LineAxis {
        self.edge.axis()
    }

    pub fn size(&self) -> f32 {
        self.size
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum TipSide {
    After(f32),
    Before(f32),
}

// Beside the pointer, or on its other side when the tip would run past the grid's edge.
fn tip_side(pointer: f32, extent: f32, offset: f32, room: f32) -> TipSide {
    if pointer + offset + room > extent {
        TipSide::Before(extent - pointer + offset)
    } else {
        TipSide::After(pointer + offset)
    }
}

impl Grid {
    pub fn set_size_tip(&mut self, tip: SizeTip) {
        self.size_tip = Some(tip);
    }

    pub(super) fn edge_size(&self, edge: Edge) -> f32 {
        match edge {
            Edge::Column(col) => self.layout.col_width(col),
            Edge::Row(row) => self.layout.row_height(row),
        }
    }

    fn set_edge_size(&mut self, edge: Edge, size: f32) {
        // The app shares the layout, and changing it here would copy all of it.
        if self.edge_size(edge) == size {
            return;
        }
        let layout = Arc::make_mut(&mut self.layout);
        match edge {
            Edge::Column(col) => {
                layout.set_col_width(col, size);
                Rc::make_mut(&mut self.center_runs).lay_out(layout);
            }
            Edge::Row(row) => layout.set_row_height(row, size),
        }
    }

    // Whole pixels, as Excel stores them, and never below the minimum: a drag does not hide.
    pub(super) fn drag_edge_to(&mut self, drag: EdgeDrag, pointer: f32, cx: &mut Context<Self>) {
        let minimum = match drag.edge {
            Edge::Column(_) => MIN_COLUMN_WIDTH,
            Edge::Row(_) => MIN_ROW_HEIGHT,
        };
        let moved = pointer - drag.start;
        // Windows also reports a move when the pointer stays where it was pressed, and that must
        // not bring a narrower line up to the minimum.
        let size = if moved.abs() < 0.5 {
            drag.start_size
        } else {
            (drag.start_size + moved).round().max(minimum)
        };
        self.set_edge_size(drag.edge, size);
        self.recompute_viewport(cx);
        cx.notify();
    }

    // Excel resizes every selected whole line of the dragged axis when the dragged line is
    // one of them, and the dragged line alone otherwise.
    pub(super) fn resized_areas(&self, edge: Edge) -> Vec<Range> {
        let line = edge.line();
        let whole_lines: Vec<Range> = self
            .selected_areas()
            .into_iter()
            .filter(|area| edge.is_whole_line_area(area))
            .collect();
        if whole_lines.iter().any(|area| area.contains(line.start)) {
            whole_lines
        } else {
            vec![line]
        }
    }

    pub(super) fn finish_edge_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.edge_drag.take() else {
            return;
        };
        let size = self.edge_size(drag.edge);
        // A click without movement is not an edit.
        if (size - drag.start_size).abs() < 0.5 {
            // Below the drag minimum too: the line goes back to what the file says.
            self.set_edge_size(drag.edge, drag.start_size);
        } else {
            cx.emit(GridEvent::LinesResized {
                resize: LineResize {
                    edge: drag.edge,
                    from: drag.start_size,
                    size,
                },
                areas: self.resized_areas(drag.edge),
            });
        }
        self.viewport_changed(cx);
    }

    // The app could not write the size, so the sheet must not keep showing it.
    pub fn revert_resize(&mut self, resize: LineResize, cx: &mut Context<Self>) {
        self.set_edge_size(resize.edge, resize.from);
        self.viewport_changed(cx);
    }

    pub(super) fn render_size_tip(&self, cx: &App) -> Option<impl IntoElement> {
        let drag = self.edge_drag?;
        let tip = self.size_tip.as_ref()?;
        let pointer = self.pointer?;
        let x = f32::from(pointer.x - self.bounds.origin.x);
        let y = f32::from(pointer.y - self.bounds.origin.y);
        let width = f32::from(self.bounds.size.width);
        let height = f32::from(self.bounds.size.height);
        let placed = div()
            .absolute()
            .debug_selector(|| "size-tip".to_string())
            .child(tip(drag.edge.axis(), self.edge_size(drag.edge), cx));
        let placed = match tip_side(x, width, TIP_OFFSET_X, TIP_ROOM_X) {
            TipSide::After(left) => placed.left(px(left)),
            TipSide::Before(right) => placed.right(px(right)),
        };
        Some(match tip_side(y, height, TIP_OFFSET_Y, TIP_ROOM_Y) {
            TipSide::After(top) => placed.top(px(top)),
            TipSide::Before(bottom) => placed.bottom(px(bottom)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{TipSide, tip_side};

    #[test]
    fn the_tip_sits_after_the_pointer_and_flips_near_the_edge() {
        assert_eq!(tip_side(100.0, 1280.0, 12.0, 220.0), TipSide::After(112.0));
        assert_eq!(tip_side(1200.0, 1280.0, 12.0, 220.0), TipSide::Before(92.0));
        assert_eq!(tip_side(770.0, 800.0, 14.0, 32.0), TipSide::Before(44.0));
    }
}
