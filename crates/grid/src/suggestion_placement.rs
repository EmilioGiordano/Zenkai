pub(crate) const WIDTH_REMS: f32 = 20.0;
pub(crate) const ROW_REMS: f32 = 1.25;
pub(crate) const ROW_PADDING_REMS: f32 = 0.5;
pub(crate) const LIST_PADDING_REMS: f32 = 0.25;
pub(crate) const HINT_GAP_REMS: f32 = 0.25;
pub(crate) const HINT_REMS: f32 = 2.5;
pub(crate) const HINT_LINE_REMS: f32 = 1.0;
pub(crate) const HINT_PADDING_REMS: f32 = 0.5;
pub(crate) const RADIUS_REMS: f32 = 0.375;
const TITLE_BAR_REMS: f32 = 34.0 / 16.0;
const BORDERS: f32 = 2.0;
const CELL_GAP: f32 = 2.0;
const WINDOW_MARGIN: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Below,
    Above,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Request {
    pub rem: f32,
    pub cell: Rect,
    pub view: Rect,
    pub window_width: f32,
    pub window_height: f32,
    pub matches: usize,
    pub hint: bool,
    pub highlighted: usize,
    pub first: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rows: usize,
    pub first: usize,
    pub side: Side,
}

pub(crate) fn height(rem: f32, rows: usize, hint: bool) -> f32 {
    let hint_rems = if hint { HINT_GAP_REMS + HINT_REMS } else { 0.0 };
    BORDERS + rem * (2.0 * LIST_PADDING_REMS + ROW_REMS * rows as f32 + hint_rems)
}

// The rules of the AutoComplete placement: grid view first, then the window, never over the cell.
pub(crate) fn place(request: Request) -> Placement {
    let Request {
        rem,
        view,
        window_width,
        window_height,
        matches,
        hint,
        highlighted,
        first,
        ..
    } = request;
    let cell = Rect {
        top: request.cell.top.max(view.top),
        bottom: request.cell.bottom.min(view.bottom),
        ..request.cell
    };
    let width = (WIDTH_REMS * rem).min(window_width - 2.0 * WINDOW_MARGIN);
    let x = left_edge(cell.left, view, width, window_width);

    let below = cell.bottom + CELL_GAP;
    let full = height(rem, matches, hint);
    let above = cell.top - CELL_GAP - full;
    let (side, y, rows) = if below + full <= view.bottom {
        (Side::Below, below, matches)
    } else if above >= view.top {
        (Side::Above, above, matches)
    } else {
        let room_below = window_height - WINDOW_MARGIN - below;
        let room_above = cell.top - CELL_GAP - TITLE_BAR_REMS * rem;
        let side = if room_below >= room_above {
            Side::Below
        } else {
            Side::Above
        };
        let room = match side {
            Side::Below => room_below,
            Side::Above => room_above,
        };
        let rows = (1..=matches)
            .rev()
            .find(|&rows| height(rem, rows, hint) <= room)
            .unwrap_or(1);
        let y = match side {
            Side::Below => below,
            Side::Above => cell.top - CELL_GAP - height(rem, rows, hint),
        };
        (side, y, rows)
    };

    let lowest_first = (highlighted + 1).saturating_sub(rows);
    let first = first
        .max(lowest_first)
        .min(highlighted)
        .min(matches.saturating_sub(rows));
    Placement {
        x,
        y,
        width,
        height: height(rem, rows, hint),
        rows,
        first,
        side,
    }
}

fn left_edge(cell_left: f32, view: Rect, width: f32, window_width: f32) -> f32 {
    let x = cell_left.max(view.left);
    let x = if width <= view.right - view.left {
        x.min(view.right - width)
    } else {
        view.left
    };
    x.min(window_width - WINDOW_MARGIN - width)
        .max(WINDOW_MARGIN)
}

#[cfg(test)]
mod tests;
