use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use zenkai_types::{
    CellPos, CellStyle, ColIdx, HAlign, Range, Rgb, Rotation, RowIdx, Underline, VAlign, ValueKind,
};

use crate::center_runs::{LaidRun, RunRows};
use crate::editor_lines;
use crate::extra_areas::VisibleExtras;
use crate::filter_button::{self, ButtonColors, ButtonState, FilterBar, Rect as ButtonRect};
use crate::grid::{EditMode, Editor, GridCell};
use crate::layout::Layout;
use crate::paint_failure::PaintFailure;
use crate::rotated_text::{self, Drawn, Face, Placement, Wrapped};
use crate::scrollbar::THICKNESS;

const CELL_PADDING: f32 = 4.0;
const SHRINK_PADDING: f32 = 6.0;
const BASE_FONT_SIZE: f32 = 13.0;
const DEFAULT_POINTS: f32 = 11.0;

/// Set by the app while the high-contrast theme is active.
pub struct HighContrast(pub bool);

impl Global for HighContrast {}

// Set by the app from its calm palette so the note triangle and hovered-cell outline
// match every theme without duplicating contrast derivation in the grid crate.
#[derive(Clone, Copy)]
pub struct NoteColors {
    pub mark: Hsla,
    pub outline: Hsla,
}

impl Global for NoteColors {}

#[derive(Clone, Copy)]
pub struct Colors {
    background: Hsla,
    foreground: Hsla,
    gridline: Hsla,
    header: Hsla,
    header_line: Hsla,
    header_text: Hsla,
    header_active: Hsla,
    header_active_text: Hsla,
    accent: Hsla,
    selection: Hsla,
    error: Hsla,
    red_text: Option<Hsla>,
    error_flag: Hsla,
    note_mark: Hsla,
    note_outline: Hsla,
    frozen: Hsla,
    frozen_alone: Hsla,
    button: ButtonColors,
}

// Excel's dark red (the Red Text preset) is too dark on a dark sheet; the file keeps its colour.
const EXCEL_DARK_RED: Rgb = Rgb(0x9C_00_06);

fn lifted_red_text(lift: Option<Hsla>, font: Option<Rgb>, fill: Option<Rgb>) -> Option<Hsla> {
    lift.filter(|_| font == Some(EXCEL_DARK_RED) && fill.is_none())
}

// Files store automatic text and borders as black; on a dark sheet they follow the theme,
// unless the cell has its own fill, which was designed for the file's colours.
fn is_automatic(color: Option<Rgb>, fill: Option<Rgb>) -> bool {
    fill.is_none() && matches!(color, None | Some(Rgb(0)))
}

fn own_colour(lift: Option<Hsla>, color: Rgb, fill: Option<Rgb>) -> Hsla {
    lifted_red_text(lift, Some(color), fill).unwrap_or_else(|| rgb_to_hsla(color))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PixelRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Clone, Copy)]
struct BorderedCell<'a> {
    style: &'a CellStyle,
    area: PixelRect,
}

struct Side {
    drawn: bool,
    color: Option<Rgb>,
    line: PixelRect,
}

struct Stroke {
    line: PixelRect,
    color: Hsla,
}

impl Stroke {
    fn bounds(&self, origin: Point<Pixels>) -> Bounds<Pixels> {
        let PixelRect { x, y, w, h } = self.line;
        rect(origin, x, y, w, h)
    }
}

// The first row and column have no neighbour pixel to share: that one is the header's.
#[derive(Clone, Copy)]
struct HeaderSize {
    height: f32,
    width: f32,
}

#[derive(Clone, Copy)]
struct BorderPalette {
    foreground: Hsla,
    lift: Option<Hsla>,
}

// Top and left lines sit on the neighbour's bottom and right pixel, so a border two adjacent
// cells share stays one pixel thin.
fn cell_sides(cell: &BorderedCell, header: HeaderSize) -> [Side; 4] {
    let BorderedCell {
        style,
        area: PixelRect { x, y, w, h },
    } = *cell;
    let top = if y > header.height { y - 1.0 } else { y };
    let left = if x > header.width { x - 1.0 } else { x };
    let colors = style.border_colors;
    let side = |drawn, color, (x, y, w, h)| Side {
        drawn,
        color,
        line: PixelRect { x, y, w, h },
    };
    [
        side(style.border_top, colors.top, (left, top, w + x - left, 1.0)),
        side(
            style.border_left,
            colors.left,
            (left, top, 1.0, h + y - top),
        ),
        side(style.border_bottom, colors.bottom, (x, y + h - 1.0, w, 1.0)),
        side(style.border_right, colors.right, (x + w - 1.0, y, 1.0, h)),
    ]
}

// Sides in the automatic colour come first and the coloured ones after every cell, so a
// neighbour's automatic side never covers a coloured one on the pixel they share.
fn for_each_border_stroke<'a>(
    cells: impl Iterator<Item = BorderedCell<'a>> + Clone,
    header: HeaderSize,
    palette: BorderPalette,
    mut paint: impl FnMut(Stroke),
) {
    let mut any_coloured = false;
    for cell in cells.clone() {
        for side in cell_sides(&cell, header) {
            if !side.drawn {
                continue;
            }
            if is_automatic(side.color, None) {
                paint(Stroke {
                    line: side.line,
                    color: palette.foreground,
                });
            } else {
                any_coloured = true;
            }
        }
    }
    if !any_coloured {
        return;
    }
    for cell in cells {
        for side in cell_sides(&cell, header) {
            if let Some(color) = side.color
                && side.drawn
                && !is_automatic(Some(color), None)
            {
                paint(Stroke {
                    line: side.line,
                    color: own_colour(palette.lift, color, None),
                });
            }
        }
    }
}

fn red_text_lift(is_dark: bool, high_contrast: bool) -> Option<Hsla> {
    match (is_dark, high_contrast) {
        (false, _) => None,
        (true, true) => Some(rgb(0xFF_80_80).into()),
        (true, false) => Some(rgb(0xD6_5A_5A).into()),
    }
}

// Excel's selection green; a lighter tone keeps contrast on dark backgrounds.
pub fn selection_accent(is_dark: bool, high_contrast: bool) -> Hsla {
    if high_contrast {
        rgb(0xFF_FF_00).into()
    } else if is_dark {
        rgb(0x4C_AF_7A).into()
    } else {
        rgb(0x21_73_46).into()
    }
}

// A little over 4.5, so rounding in another contrast formula cannot dip under it.
const MIN_FILTER_CONTRAST: f32 = 4.51;
const MIX_STEPS: u32 = 50;

fn bytes(color: Hsla) -> [u8; 3] {
    let color = color.to_rgb();
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u8)
}

fn luminance(color: [u8; 3]) -> f32 {
    let linear = |byte: u8| {
        let value = f32::from(byte) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
}

// WCAG contrast of two colours as the screen shows them, in 8 bits per channel.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

// Filtered row numbers, the funnel and the button border. Each theme starts from its blue
// and moves toward its text colour until the blue reads at 4.5:1 on the headings.
pub fn filter_blue(is_dark: bool, high_contrast: bool, table_head: Hsla, foreground: Hsla) -> Hsla {
    let blue: Hsla = if high_contrast {
        rgb(0x5C_C8_FF).into()
    } else if is_dark {
        rgb(0x6A_B0_F3).into()
    } else {
        rgb(0x0B_5C_AD).into()
    };
    let (from, to, head) = (bytes(blue), bytes(foreground), bytes(table_head));
    (0..=MIX_STEPS)
        .map(|step| {
            let towards = step as f32 / MIX_STEPS as f32;
            [0, 1, 2].map(|i| {
                (f32::from(from[i]) + (f32::from(to[i]) - f32::from(from[i])) * towards).round()
                    as u8
            })
        })
        .find(|mixed| contrast(*mixed, head) >= MIN_FILTER_CONTRAST)
        .map_or(foreground, |[r, g, b]| {
            rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into()
        })
}

// In Zenkai Light `secondary_hover` is the same colour as `secondary`, so the hovered and
// open button would not change; there the boards use `accent`.
pub fn hover_face(is_dark: bool, secondary_hover: Hsla, accent: Hsla) -> Hsla {
    if is_dark { secondary_hover } else { accent }
}

// With the gridlines hidden the divider is the only line that marks the frozen panes, so
// it is drawn at full strength to stay at least 3:1 against the background.
pub fn frozen_divider(muted_foreground: Hsla, gridlines_shown: bool) -> Hsla {
    if gridlines_shown {
        muted_foreground.opacity(0.6)
    } else {
        muted_foreground
    }
}

impl Colors {
    pub fn from_theme(cx: &App) -> Colors {
        let theme = cx.theme();
        let high_contrast = cx.try_global::<HighContrast>().is_some_and(|h| h.0);
        let accent = selection_accent(theme.mode.is_dark(), high_contrast);
        Colors {
            background: theme.background,
            foreground: theme.foreground,
            gridline: theme.border.opacity(0.6),
            header: theme.table_head,
            header_line: theme.border.opacity(0.6),
            header_text: theme.muted_foreground,
            header_active: theme.border,
            header_active_text: accent,
            accent,
            selection: accent.opacity(if high_contrast { 0.3 } else { 0.14 }),
            error: theme.danger,
            red_text: red_text_lift(theme.mode.is_dark(), high_contrast),
            // The green corner triangle: the selection green in both themes, and
            // the one new token of the High Contrast palette.
            error_flag: if high_contrast {
                rgb(0x00_FF_00).into()
            } else {
                accent
            },
            note_mark: cx
                .try_global::<NoteColors>()
                .map_or(theme.danger, |colors| colors.mark),
            note_outline: cx.try_global::<NoteColors>().map_or(
                if high_contrast {
                    theme.foreground
                } else {
                    theme.muted_foreground
                },
                |colors| colors.outline,
            ),
            frozen: frozen_divider(theme.muted_foreground, true),
            frozen_alone: frozen_divider(theme.muted_foreground, false),
            button: ButtonColors {
                face: theme.secondary,
                face_hover: hover_face(theme.mode.is_dark(), theme.secondary_hover, theme.accent),
                border: theme.border,
                glyph: theme.muted_foreground,
                glyph_hover: theme.foreground,
                strong: theme.foreground,
                filter_blue: filter_blue(
                    theme.mode.is_dark(),
                    high_contrast,
                    theme.table_head,
                    theme.foreground,
                ),
            },
        }
    }

    pub fn cell_text(&self, kind: ValueKind, font_color: Option<Rgb>, fill: Option<Rgb>) -> Hsla {
        match (kind, font_color) {
            (ValueKind::Error, _) => self.error,
            _ if is_automatic(font_color, fill) => self.foreground,
            (_, Some(rgb_color)) => own_colour(self.red_text, rgb_color, fill),
            (_, None) => rgb(0x000000).into(),
        }
    }

    pub fn sheet_background(&self) -> Hsla {
        self.background
    }
}

pub struct Frame {
    pub layout: Arc<Layout>,
    pub cells: Rc<HashMap<CellPos, GridCell>>,
    pub center_runs: Rc<RunRows>,
    pub shown_rows: Vec<RowIdx>,
    pub shown_cols: Vec<ColIdx>,
    pub selection: Range,
    pub extra_selections: Arc<[Range]>,
    pub active: CellPos,
    pub editor: Option<Editor>,
    pub marquee: Arc<[Range]>,
    pub pending: Option<Range>,
    pub review_marks: Rc<HashSet<CellPos>>,
    pub note_marks: Rc<HashSet<CellPos>>,
    pub note_outline: Option<CellPos>,
    pub fill_target: Option<Range>,
    pub zoom: f32,
    pub focused: bool,
    pub colors: Colors,
    pub font: SharedString,
    pub frozen_rows: u32,
    pub frozen_cols: u16,
    pub merges: Rc<Vec<Range>>,
    pub formula_refs: Vec<Range>,
    pub row_header: f32,
    pub header_height: f32,
    pub gridlines: bool,
    pub headings: bool,
    pub filter: Option<Arc<FilterBar>>,
    pub filter_open: Option<ColIdx>,
    pub filter_hover: Option<ColIdx>,
}

const FILL_HANDLE: f32 = 7.0;
pub const PENDING_COLOR: u32 = 0xD9_A0_3F;
const REVIEW_STRIPE: f32 = 3.0;
const ERROR_TRIANGLE: f32 = 7.0;
const NOTE_TRIANGLE: f32 = 7.0;
// A 1 px perpendicular halo around the 45-degree hypotenuse adds sqrt(2) px along each leg.
const NOTE_HALO: f32 = NOTE_TRIANGLE + std::f32::consts::SQRT_2;

fn paint_error_triangle(
    window: &mut Window,
    origin: Point<Pixels>,
    x: f32,
    y: f32,
    size: f32,
    color: Hsla,
) {
    let mut builder = gpui_kit::PathBuilder::fill();
    builder.move_to(point(origin.x + px(x), origin.y + px(y)));
    builder.line_to(point(origin.x + px(x + size), origin.y + px(y)));
    builder.line_to(point(origin.x + px(x), origin.y + px(y + size)));
    builder.close();
    match builder.build() {
        Ok(path) => window.paint_path(path, color),
        Err(error) => {
            if PaintFailure::ErrorTriangle.first_occurrence() {
                tracing::warn!(%error, "failed to build the error triangle path");
            }
        }
    }
}

fn paint_note_triangle(
    window: &mut Window,
    origin: Point<Pixels>,
    right: f32,
    top: f32,
    size: f32,
    color: Hsla,
) {
    let mut builder = gpui_kit::PathBuilder::fill();
    builder.move_to(point(origin.x + px(right - size), origin.y + px(top)));
    builder.line_to(point(origin.x + px(right), origin.y + px(top)));
    builder.line_to(point(origin.x + px(right), origin.y + px(top + size)));
    builder.close();
    match builder.build() {
        Ok(path) => window.paint_path(path, color),
        Err(error) => {
            if PaintFailure::NoteTriangle.first_occurrence() {
                tracing::warn!(%error, "failed to build the note triangle path");
            }
        }
    }
}

pub(crate) fn note_in_merge(merge: Range, marks: &HashSet<CellPos>) -> Option<CellPos> {
    if marks.contains(&merge.start) {
        return Some(merge.start);
    }
    if merge.cell_count() <= marks.len() as u64 {
        merge.positions().find(|pos| marks.contains(pos))
    } else {
        marks
            .iter()
            .copied()
            .filter(|pos| merge.contains(*pos))
            .min_by_key(|pos| (pos.row, pos.col))
    }
}

fn visible_note_marks(
    marks: &HashSet<CellPos>,
    columns: &Columns,
    rows: &Rows,
    merges: &[Range],
    layout: &Layout,
    frozen_rows: u32,
    frozen_cols: u16,
) -> Vec<(CellPos, PixelRect)> {
    if marks.is_empty() {
        return Vec::new();
    }
    let mut drawn = Vec::new();
    for &(row, y, h) in &rows.ys {
        if h <= 0.0 {
            continue;
        }
        for &(col, x, w) in &columns.xs {
            if w <= 0.0 {
                continue;
            }
            let pos = CellPos::new(row, col);
            if marks.contains(&pos) && !merges.iter().any(|merge| merge.contains(pos)) {
                drawn.push((pos, PixelRect { x, y, w, h }));
            }
        }
    }
    for merge in merges {
        let Some(note_pos) = note_in_merge(*merge, marks) else {
            continue;
        };
        let top_row = layout.row_from(merge.start.row);
        if top_row > merge.end.row || layout.row_height(top_row) <= 0.0 {
            continue;
        }
        let col_runs = layout.shown_col_runs(merge.start.col, merge.end.col);
        let Some(&(_, right_col)) = col_runs.last() else {
            continue;
        };
        let Some((y_top, h_top)) = rows.find(top_row).filter(|&(_, h)| h > 0.0) else {
            continue;
        };
        let Some((x_right, w_right)) = columns.find(right_col).filter(|&(_, w)| w > 0.0) else {
            continue;
        };
        let row_frozen = top_row.get() < frozen_rows;
        let col_frozen = right_col.get() < frozen_cols;
        let left_x = columns
            .xs
            .iter()
            .find(|&&(col, _, w)| {
                w > 0.0
                    && (merge.start.col..=right_col).contains(&col)
                    && (col.get() < frozen_cols) == col_frozen
            })
            .map_or(x_right, |&(_, x, _)| x);
        let bottom_y = rows
            .ys
            .iter()
            .rev()
            .find(|&&(row, _, h)| {
                h > 0.0
                    && (top_row..=merge.end.row).contains(&row)
                    && (row.get() < frozen_rows) == row_frozen
            })
            .map_or(y_top + h_top, |&(_, y, h)| y + h);
        drawn.push((
            note_pos,
            PixelRect {
                x: left_x,
                y: y_top,
                w: x_right + w_right - left_x,
                h: bottom_y - y_top,
            },
        ));
    }
    drawn
}
const MAX_WRAPPED_CHARS: usize = 2_000;

// Excel's reference colours while editing a formula, in order of appearance.
const REFERENCE_COLORS: [u32; 6] = [0x1F6FD1, 0xD0342C, 0x7A3FB5, 0x1E8C4E, 0xB5651D, 0xC2185B];

struct Columns {
    xs: Vec<(ColIdx, f32, f32)>,
}

impl Columns {
    fn find(&self, col: ColIdx) -> Option<(f32, f32)> {
        self.xs
            .iter()
            .find(|(c, _, _)| *c == col)
            .map(|(_, x, w)| (*x, *w))
    }

    fn starting_at(&self, col: ColIdx) -> Option<(f32, f32)> {
        if col < self.xs.first()?.0 {
            return None;
        }
        let at = self.xs.partition_point(|(c, _, _)| *c < col);
        self.xs.get(at).map(|(_, x, w)| (*x, *w))
    }

    fn ending_at(&self, col: ColIdx) -> Option<(f32, f32)> {
        if col > self.xs.last()?.0 {
            return None;
        }
        let at = self.xs.partition_point(|(c, _, _)| *c <= col);
        self.xs.get(at.checked_sub(1)?).map(|(_, x, w)| (*x, *w))
    }
}

struct Rows {
    ys: Vec<(RowIdx, f32, f32)>,
}

impl Rows {
    fn find(&self, row: RowIdx) -> Option<(f32, f32)> {
        self.ys
            .iter()
            .find(|(r, _, _)| *r == row)
            .map(|(_, y, h)| (*y, *h))
    }

    fn starting_at(&self, row: RowIdx) -> Option<(f32, f32)> {
        if row < self.ys.first()?.0 {
            return None;
        }
        let at = self.ys.partition_point(|(r, _, _)| *r < row);
        self.ys.get(at).map(|(_, y, h)| (*y, *h))
    }

    fn ending_at(&self, row: RowIdx) -> Option<(f32, f32)> {
        if row > self.ys.last()?.0 {
            return None;
        }
        let at = self.ys.partition_point(|(r, _, _)| *r <= row);
        self.ys.get(at.checked_sub(1)?).map(|(_, y, h)| (*y, *h))
    }
}

fn rgb_to_hsla(color: Rgb) -> Hsla {
    rgb(color.0).into()
}

fn rect(origin: Point<Pixels>, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x + px(x), origin.y + px(y)),
        size(px(w.max(0.0)), px(h.max(0.0))),
    )
}

fn columns(frame: &Frame, width: f32) -> Columns {
    let z = frame.zoom;
    let mut x = frame.row_header * z;
    let mut xs = Vec::with_capacity(usize::from(frame.frozen_cols) + frame.shown_cols.len());
    let frozen = (0..frame.frozen_cols).map(|c| ColIdx::clamped(i64::from(c)));
    for col in frozen.chain(frame.shown_cols.iter().copied()) {
        if x >= width {
            break;
        }
        let w = frame.layout.col_width(col) * z;
        xs.push((col, x, w));
        x += w;
    }
    Columns { xs }
}

fn rows(frame: &Frame, height: f32) -> Rows {
    let z = frame.zoom;
    let mut y = frame.header_height * z;
    let mut ys = Vec::with_capacity(frame.frozen_rows as usize + frame.shown_rows.len());
    let frozen = (0..frame.frozen_rows).map(|r| RowIdx::clamped(i64::from(r)));
    for row in frozen.chain(frame.shown_rows.iter().copied()) {
        if y >= height {
            break;
        }
        let h = frame.layout.row_height(row) * z;
        ys.push((row, y, h));
        y += h;
    }
    Rows { ys }
}

pub fn paint(frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let z = frame.zoom;
    let c = frame.colors;
    let origin = bounds.origin;
    window.paint_quad(fill(bounds, c.background));

    let columns = columns(frame, f32::from(bounds.size.width));
    let rows = rows(frame, f32::from(bounds.size.height));
    let right = columns.xs.last().map_or(0.0, |(_, x, w)| x + w);
    let bottom = rows.ys.last().map_or(0.0, |(_, y, h)| y + h);

    let font_size = BASE_FONT_SIZE * z;
    let line_height = px(font_size * 1.3);
    let editing = frame.editor.as_ref().map(|e| e.pos);
    let visible = match (
        columns.xs.first(),
        columns.xs.last(),
        rows.ys.first(),
        rows.ys.last(),
    ) {
        (Some(c0), Some(c1), Some(r0), Some(r1)) => Some(Range::new(
            CellPos::new(r0.0, c0.0),
            CellPos::new(r1.0, c1.0),
        )),
        _ => None,
    };
    let merges: Vec<Range> = frame
        .merges
        .iter()
        .filter(|m| visible.is_some_and(|v| v.intersects(m)))
        .copied()
        .collect();
    let merged = |pos: CellPos| merges.iter().any(|m| m.contains(pos));

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for (row, y, h) in &rows.ys {
            for (col, x, w) in &columns.xs {
                let pos = CellPos::new(*row, *col);
                if let Some(fill_color) = frame.cells.get(&pos).and_then(|cell| cell.style.fill) {
                    window.paint_quad(fill(rect(origin, *x, *y, *w, *h), rgb_to_hsla(fill_color)));
                }
                if frame.review_marks.contains(&pos) {
                    let amber: Hsla = rgb(PENDING_COLOR).into();
                    window.paint_quad(fill(rect(origin, *x, *y, *w, *h), amber.opacity(0.18)));
                    window.paint_quad(fill(rect(origin, *x, *y, REVIEW_STRIPE * z, *h), amber));
                }
                if frame
                    .cells
                    .get(&pos)
                    .is_some_and(|cell| cell.number_as_text)
                {
                    paint_error_triangle(window, origin, *x, *y, ERROR_TRIANGLE * z, c.error_flag);
                }
            }
        }

        if frame.gridlines {
            for (_, x, w) in &columns.xs {
                window.paint_quad(fill(
                    rect(origin, x + w - 1.0, frame.header_height * z, 1.0, bottom),
                    c.gridline,
                ));
            }
            for (_, y, h) in &rows.ys {
                window.paint_quad(fill(
                    rect(origin, frame.row_header * z, y + h - 1.0, right, 1.0),
                    c.gridline,
                ));
            }
        }

        for merge in &merges {
            let Some(area) = range_rect(*merge, &columns, &rows, origin) else {
                continue;
            };
            let cell = frame.cells.get(&merge.start);
            let background = cell
                .and_then(|cell| cell.style.fill)
                .map_or(c.background, rgb_to_hsla);
            let inner = Bounds::new(
                area.origin,
                size(area.size.width - px(1.0), area.size.height - px(1.0)),
            );
            window.paint_quad(fill(inner, background));
            if let Some(cell) = cell
                && !cell.text.is_empty()
                && Some(merge.start) != editing
            {
                paint_cell_text(frame, cell, area, area.size.width, window, cx);
            }
        }

        let bordered = rows.ys.iter().flat_map(|(row, y, h)| {
            columns.xs.iter().filter_map(|(col, x, w)| {
                let pos = CellPos::new(*row, *col);
                if Some(pos) == editing || merged(pos) {
                    return None;
                }
                let cell = frame.cells.get(&pos)?;
                Some(BorderedCell {
                    style: &cell.style,
                    area: PixelRect {
                        x: *x,
                        y: *y,
                        w: *w,
                        h: *h,
                    },
                })
            })
        });
        for_each_border_stroke(
            bordered,
            HeaderSize {
                height: frame.header_height,
                width: frame.row_header,
            },
            BorderPalette {
                foreground: c.foreground,
                lift: c.red_text,
            },
            |stroke| window.paint_quad(fill(stroke.bounds(origin), stroke.color)),
        );

        for (row, y, h) in &rows.ys {
            for (col_index, (col, x, w)) in columns.xs.iter().enumerate() {
                let pos = CellPos::new(*row, *col);
                if Some(pos) == editing || merged(pos) {
                    continue;
                }
                let Some(cell) = frame.cells.get(&pos) else {
                    continue;
                };
                // A rotated cell never joins a centre run: it paints its own cell,
                // clipped, instead of spilling over the run.
                if cell.text.is_empty() || (!is_rotated(cell) && frame.center_runs.covers(pos)) {
                    continue;
                }
                let reserve = header_reserve(frame, pos, *w, *h);
                let overflow = if reserve == 0.0 && overflows_right(cell) {
                    columns.xs[col_index + 1..]
                        .iter()
                        .take_while(|(next, _, _)| {
                            let next = CellPos::new(*row, *next);
                            !frame.cells.get(&next).is_some_and(|n| !n.text.is_empty())
                                && !merged(next)
                                && Some(next) != editing
                        })
                        .map(|(_, _, w)| *w)
                        .sum::<f32>()
                } else {
                    0.0
                };
                let area = rect(origin, *x, *y, w - reserve, *h);
                paint_cell_text(frame, cell, area, px(w - reserve + overflow), window, cx);
            }
        }

        paint_center_runs(frame, &columns, &rows, origin, &merges, window, cx);

        let divider = if frame.gridlines {
            c.frozen
        } else {
            c.frozen_alone
        };
        if frame.frozen_rows > 0
            && let Some((_, y, h)) = rows.ys.get(frame.frozen_rows as usize - 1)
        {
            window.paint_quad(fill(rect(origin, 0.0, y + h - 1.0, right, 1.0), divider));
        }
        if frame.frozen_cols > 0
            && let Some((_, x, w)) = columns.xs.get(usize::from(frame.frozen_cols) - 1)
        {
            window.paint_quad(fill(rect(origin, x + w - 1.0, 0.0, 1.0, bottom), divider));
        }

        let extras = visible_extras(frame, &columns, &rows);
        paint_note_outline(frame, &columns, &rows, &merges, origin, bounds, window);
        paint_selection(frame, &extras, &columns, &rows, origin, bounds, window);
        paint_filter_buttons(frame, &columns, &rows, origin, bounds, window);
        paint_note_marks(frame, &columns, &rows, &merges, origin, bounds, window);
        if frame.headings {
            paint_headers(
                frame,
                &extras,
                &columns,
                &rows,
                origin,
                bounds,
                line_height,
                window,
                cx,
            );
        }
        if let Some(editor) = &frame.editor {
            paint_editor(frame, editor, &columns, &rows, bounds, window, cx);
        }
    });
}

// How much of a header cell the filter button takes from its text.
fn header_reserve(frame: &Frame, pos: CellPos, width: f32, height: f32) -> f32 {
    let Some(bar) = frame.filter.as_deref() else {
        return 0.0;
    };
    if !bar.is_header_cell(pos) || !bar.has_button(pos.col) {
        return 0.0;
    }
    let cell = ButtonRect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    filter_button::text_reserve(cell, frame.zoom, CELL_PADDING * frame.zoom)
}

fn paint_filter_buttons(
    frame: &Frame,
    columns: &Columns,
    rows: &Rows,
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let Some(bar) = frame.filter.as_deref() else {
        return;
    };
    let Some((y, height)) = rows.find(bar.header_row()) else {
        return;
    };
    let z = frame.zoom;
    let body = Bounds::new(
        point(
            origin.x + px(frame.row_header * z),
            origin.y + px(frame.header_height * z),
        ),
        size(
            bounds.size.width - px(frame.row_header * z),
            bounds.size.height - px(frame.header_height * z),
        ),
    );
    window.with_content_mask(Some(ContentMask { bounds: body }), |window| {
        for (col, x, width) in &columns.xs {
            if !bar.has_button(*col) {
                continue;
            }
            let cell = ButtonRect {
                x: *x,
                y,
                width: *width,
                height,
            };
            let Some(button) = filter_button::button_box(cell, z) else {
                continue;
            };
            let state = if frame.filter_open == Some(*col) {
                ButtonState::Open
            } else if frame.filter_hover == Some(*col) {
                ButtonState::Hover
            } else {
                ButtonState::Idle
            };
            filter_button::paint_button(
                button,
                origin,
                state,
                bar.is_filtered(*col),
                frame.colors.button,
                window,
            );
        }
    });
}

fn paint_note_outline(
    frame: &Frame,
    columns: &Columns,
    rows: &Rows,
    merges: &[Range],
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let Some(pos) = frame.note_outline else {
        return;
    };
    let range = merges
        .iter()
        .find(|merge| merge.contains(pos))
        .copied()
        .unwrap_or_else(|| Range::single(pos));
    if range.contains(frame.active) {
        return;
    }
    let Some(area) = range_rect(range, columns, rows, origin) else {
        return;
    };
    let z = frame.zoom;
    let body = Bounds::new(
        point(
            origin.x + px(frame.row_header * z),
            origin.y + px(frame.header_height * z),
        ),
        size(
            bounds.size.width - px(frame.row_header * z),
            bounds.size.height - px(frame.header_height * z),
        ),
    );
    window.with_content_mask(Some(ContentMask { bounds: body }), |window| {
        window.paint_quad(quad(
            area,
            px(0.0),
            transparent_black(),
            px(1.0),
            frame.colors.note_outline,
            BorderStyle::Solid,
        ));
    });
}

fn paint_note_marks(
    frame: &Frame,
    columns: &Columns,
    rows: &Rows,
    merges: &[Range],
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let marks = visible_note_marks(
        &frame.note_marks,
        columns,
        rows,
        merges,
        &frame.layout,
        frame.frozen_rows,
        frame.frozen_cols,
    );
    if marks.is_empty() {
        return;
    }
    let z = frame.zoom;
    let body_left = frame.row_header * z;
    let body_top = frame.header_height * z;
    let body_right = f32::from(bounds.size.width);
    let body_bottom = f32::from(bounds.size.height);
    for (_, area) in marks {
        let x0 = area.x.max(body_left);
        let y0 = area.y.max(body_top);
        let x1 = (area.x + area.w).min(body_right);
        let y1 = (area.y + area.h).min(body_bottom);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let clip = rect(origin, x0, y0, x1 - x0, y1 - y0);
        let right = area.x + area.w;
        let top = area.y;
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            paint_note_triangle(
                window,
                origin,
                right,
                top,
                NOTE_HALO * z,
                frame.colors.background,
            );
            paint_note_triangle(
                window,
                origin,
                right,
                top,
                NOTE_TRIANGLE * z,
                frame.colors.note_mark,
            );
        });
    }
}

fn overflows_right(cell: &GridCell) -> bool {
    cell.kind == ValueKind::Text
        && !cell.style.wrap
        && !cell.style.shrink
        && !is_rotated(cell)
        && matches!(cell.style.align, HAlign::General | HAlign::Left)
}

fn is_stacked(cell: &GridCell) -> bool {
    matches!(cell.style.rotation, Rotation::Stacked)
}

// A file-only value outside the drawable range (`Rotation::Kept`) is neither angled nor
// stacked, so it draws flat, like rotation off.
fn angled_degrees(cell: &GridCell) -> Option<i16> {
    match cell.style.rotation {
        Rotation::Degrees(degrees) => Some(degrees),
        _ => None,
    }
}

fn is_rotated(cell: &GridCell) -> bool {
    is_stacked(cell) || angled_degrees(cell).is_some()
}

fn text_run(frame: &Frame, cell: &GridCell, len: usize, color: Hsla) -> TextRun {
    let mut font = font(frame.font.clone());
    if cell.style.bold {
        font.weight = FontWeight::BOLD;
    }
    if cell.style.italic {
        font.style = FontStyle::Italic;
    }
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: (cell.style.underline != Underline::None).then(|| UnderlineStyle {
            thickness: px(1.0),
            color: Some(color),
            wavy: false,
        }),
        strikethrough: cell.style.strike.then(|| StrikethroughStyle {
            thickness: px(1.0),
            color: Some(color),
        }),
    }
}

struct TextMetrics {
    color: Hsla,
    font_size: Pixels,
    line_height: Pixels,
    padding: Pixels,
}

fn text_metrics(frame: &Frame, cell: &GridCell) -> TextMetrics {
    let color = frame
        .colors
        .cell_text(cell.kind, cell.style.font_color, cell.style.fill);
    let points = cell.style.font_size.unwrap_or(DEFAULT_POINTS);
    let font_size = px(BASE_FONT_SIZE * points / DEFAULT_POINTS * frame.zoom);
    TextMetrics {
        color,
        font_size,
        line_height: font_size * 1.3,
        padding: px(CELL_PADDING * frame.zoom),
    }
}

fn shaped_line(
    frame: &Frame,
    cell: &GridCell,
    text: SharedString,
    metrics: &TextMetrics,
    window: &mut Window,
) -> ShapedLine {
    // A shaped line cannot hold a line break; unwrapped cells show it as nothing, as Excel does.
    let text = if text.contains(['\n', '\r']) {
        text.replace(['\n', '\r'], "").into()
    } else {
        text
    };
    let run = text_run(frame, cell, text.len(), metrics.color);
    window
        .text_system()
        .shape_line(text, metrics.font_size, &[run], None)
}

// Like wrapped text, a single line never shows more than a couple of thousand
// characters, so a 32k-character cell is not shaped in full every frame.
fn shown_text(cell: &GridCell) -> SharedString {
    match cell.text.char_indices().nth(MAX_WRAPPED_CHARS) {
        Some((cut, _)) => cell.text[..cut].to_string().into(),
        None => cell.text.clone(),
    }
}

// Excel never truncates a number: within `avail` it first tries shorter spellings,
// then shows #### instead, unless Shrink to Fit scales the text down to fit.
fn single_line(
    frame: &Frame,
    cell: &GridCell,
    metrics: &TextMetrics,
    avail: Pixels,
    window: &mut Window,
) -> Option<(ShapedLine, Pixels)> {
    let fits = |width: Pixels| width + metrics.padding * 2.0 <= avail;
    let mut line = shaped_line(frame, cell, shown_text(cell), metrics, window);
    if cell.kind == ValueKind::Number && !fits(line.width) && cell.style.shows_numbers_as_general()
    {
        for spelling in crate::general::shorter_spellings(&cell.text) {
            let shorter = shaped_line(frame, cell, spelling.into(), metrics, window);
            if fits(shorter.width) {
                line = shorter;
                break;
            }
        }
    }
    let shrink_room = (avail - px(2.0 * SHRINK_PADDING * frame.zoom)).max(px(1.0));
    if cell.style.shrink && line.width > shrink_room {
        let font_size = px(f32::from(metrics.font_size) * shrink_scale(shrink_room, line.width));
        // Text shrunk below a pixel shows nothing, so it is not shaped at all.
        if font_size < px(1.0) {
            return None;
        }
        let shrunk = TextMetrics {
            font_size,
            line_height: font_size * 1.3,
            ..*metrics
        };
        let line = shaped_line(frame, cell, shown_text(cell), &shrunk, window);
        return Some((line, shrunk.line_height));
    }
    if cell.kind == ValueKind::Number && !fits(line.width) {
        let hash = shaped_line(frame, cell, "#".into(), metrics, window)
            .width
            .max(px(1.0));
        let count = ((avail - metrics.padding * 2.0) / hash).floor().max(1.0) as usize;
        line = shaped_line(frame, cell, "#".repeat(count).into(), metrics, window);
    }
    Some((line, metrics.line_height))
}

// Shrink scales the unrotated fit first, then the text rotates: a line shrunk below a
// pixel shows nothing, like single-line text.
fn shrink_for_rotation(
    frame: &Frame,
    cell: &GridCell,
    metrics: &TextMetrics,
    avail: Pixels,
    window: &mut Window,
) -> Option<TextMetrics> {
    let line = shaped_line(frame, cell, shown_text(cell), metrics, window);
    let shrink_room = (avail - px(2.0 * SHRINK_PADDING * frame.zoom)).max(px(1.0));
    if cell.style.shrink && line.width > shrink_room {
        let font_size = px(f32::from(metrics.font_size) * shrink_scale(shrink_room, line.width));
        if font_size < px(1.0) {
            return None;
        }
        return Some(TextMetrics {
            color: metrics.color,
            font_size,
            line_height: font_size * 1.3,
            padding: metrics.padding,
        });
    }
    Some(TextMetrics {
        color: metrics.color,
        font_size: metrics.font_size,
        line_height: metrics.line_height,
        padding: metrics.padding,
    })
}

// As in Excel, each line of a stacked text is a column of upright characters, left to right. A
// rotated cell never joins a centre run, so this always paints the cell's own text.
fn paint_stacked_text(
    frame: &Frame,
    cell: &GridCell,
    bounds: Bounds<Pixels>,
    metrics: &TextMetrics,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(shrunk) = shrink_for_rotation(frame, cell, metrics, bounds.size.width, window) else {
        return;
    };
    let text = shown_text(cell);
    let lines: Vec<&str> = text.split('\n').collect();
    let half = bounds.size.width / 2.0;
    window.with_content_mask(Some(cell_clip(bounds)), |window| {
        for (index, line) in lines.iter().enumerate() {
            let offset = stacked_column_offset(index, lines.len(), shrunk.line_height);
            if offset.abs() > half + shrunk.line_height / 2.0 {
                continue;
            }
            let column = Bounds::new(
                point(bounds.origin.x + offset, bounds.origin.y),
                bounds.size,
            );
            paint_stacked_column(frame, cell, line, column, &shrunk, window, cx);
        }
    });
}

fn stacked_column_offset(index: usize, columns: usize, pitch: Pixels) -> Pixels {
    pitch * (index as f32 - (columns as f32 - 1.0) / 2.0)
}

// `bounds` is the cell moved to where the column is: each one is aligned on its own.
fn paint_stacked_column(
    frame: &Frame,
    cell: &GridCell,
    text: &str,
    bounds: Bounds<Pixels>,
    metrics: &TextMetrics,
    window: &mut Window,
    cx: &mut App,
) {
    let text = text.trim_end_matches('\r');
    let height = metrics.line_height * (text.chars().count() as f32);
    let mut y = vertical_origin(cell.style.valign, bounds, height, frame.zoom);
    let first = first_visible_line(
        f32::from(y),
        f32::from(bounds.origin.y),
        f32::from(metrics.line_height),
    );
    y += metrics.line_height * (first as f32);
    for character in text.chars().skip(first) {
        if y > bounds.origin.y + bounds.size.height {
            break;
        }
        let line = shaped_line(frame, cell, character.to_string().into(), metrics, window);
        let x = bounds.origin.x + (bounds.size.width - line.width) / 2.0;
        if let Err(error) = line.paint(
            point(x, y),
            metrics.line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) && PaintFailure::CellText.first_occurrence()
        {
            tracing::warn!(%error, "failed to paint stacked cell text");
        }
        y += metrics.line_height;
    }
}

// Lines above the cell are skipped before they are shaped: a 2,000 character cell with
// bottom alignment starts far above the top and only its last lines show.
fn first_visible_line(first_top: f32, cell_top: f32, line_height: f32) -> usize {
    if line_height <= 0.0 || first_top >= cell_top {
        return 0;
    }
    (((cell_top - first_top) / line_height).ceil() as usize).saturating_sub(1)
}

// Angled text never spills into neighbours and never shows `####`: a rotated number
// draws clipped like any rotated text. The line turns about its own centre, which sits at
// the centre of the cell, with shrink applied to the unrotated fit first.
fn paint_angled_text(
    frame: &Frame,
    cell: &GridCell,
    bounds: Bounds<Pixels>,
    metrics: &TextMetrics,
    degrees: i16,
    window: &mut Window,
    cx: &mut App,
) {
    if cell.style.wrap && cell.kind == ValueKind::Text {
        paint_angled_wrapped(frame, cell, bounds, metrics, degrees, window, cx);
        return;
    }
    let Some(shrunk) = shrink_for_rotation(frame, cell, metrics, bounds.size.width, window) else {
        return;
    };
    let line = shaped_line(frame, cell, shown_text(cell), &shrunk, window);
    let face = rotated_face(frame, cell, &shrunk);
    let at = placement(bounds, degrees);
    let drawn = window.with_content_mask(Some(cell_clip(bounds)), |window| {
        rotated_text::paint_line(&line, &face, &at, window, cx)
    });
    match drawn {
        Ok(Drawn::Rotated) => {}
        // Over the sprite budget the text stays readable: upright, centred, clipped.
        Ok(Drawn::Flat) => {
            let x = bounds.origin.x + (bounds.size.width - line.width) / 2.0;
            let y = bounds.origin.y + (bounds.size.height - shrunk.line_height) / 2.0;
            window.with_content_mask(Some(cell_clip(bounds)), |window| {
                if let Err(error) = line.paint(
                    point(x, y),
                    shrunk.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                ) && PaintFailure::CellText.first_occurrence()
                {
                    tracing::warn!(%error, "failed to paint flat rotated cell text");
                }
            });
        }
        Err(error) => {
            if PaintFailure::CellText.first_occurrence() {
                tracing::warn!(%error, "failed to paint rotated cell text");
            }
        }
    }
}

// Wrap breaks at the cell width as upright wrapped text does, and the block of lines
// turns as one piece; Wrap wins over Shrink, as upright.
fn paint_angled_wrapped(
    frame: &Frame,
    cell: &GridCell,
    bounds: Bounds<Pixels>,
    metrics: &TextMetrics,
    degrees: i16,
    window: &mut Window,
    cx: &mut App,
) {
    let width = (bounds.size.width - metrics.padding * 2.0).max(px(1.0));
    let text = shown_text(cell);
    let Some(lines) = shape_wrapped(frame, cell, metrics, &text, width, window) else {
        return;
    };
    let wrapped = Wrapped {
        lines: &lines,
        text: &text,
        width,
        align: wrap_align(cell),
    };
    let face = rotated_face(frame, cell, metrics);
    let at = placement(bounds, degrees);
    let drawn = window.with_content_mask(Some(cell_clip(bounds)), |window| {
        rotated_text::paint_wrapped(&wrapped, &face, &at, window, cx)
    });
    match drawn {
        Ok(Drawn::Rotated) => {}
        Ok(Drawn::Flat) => paint_wrapped_text(frame, cell, bounds, metrics, window, cx),
        Err(error) => {
            if PaintFailure::WrappedText.first_occurrence() {
                tracing::warn!(%error, "failed to paint rotated wrapped cell text");
            }
        }
    }
}

fn placement(bounds: Bounds<Pixels>, degrees: i16) -> Placement {
    Placement {
        center: bounds.center(),
        cell: bounds.size,
        degrees,
    }
}

fn rotated_face<'a>(frame: &'a Frame, cell: &GridCell, metrics: &TextMetrics) -> Face<'a> {
    Face {
        family: &frame.font,
        font_size: metrics.font_size,
        line_height: metrics.line_height,
        color: metrics.color,
        bold: cell.style.bold,
        italic: cell.style.italic,
        underline: cell.style.underline != Underline::None,
        strike: cell.style.strike,
    }
}

fn cell_clip(bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
    ContentMask {
        bounds: Bounds::new(
            bounds.origin,
            size(bounds.size.width - px(1.0), bounds.size.height - px(1.0)),
        ),
    }
}

fn paint_cell_text(
    frame: &Frame,
    cell: &GridCell,
    bounds: Bounds<Pixels>,
    max_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let metrics = text_metrics(frame, cell);
    if is_stacked(cell) {
        paint_stacked_text(frame, cell, bounds, &metrics, window, cx);
        return;
    }
    if let Some(degrees) = angled_degrees(cell) {
        paint_angled_text(frame, cell, bounds, &metrics, degrees, window, cx);
        return;
    }
    if cell.style.wrap && cell.kind == ValueKind::Text {
        paint_wrapped_text(frame, cell, bounds, &metrics, window, cx);
        return;
    }
    let Some((line, line_height)) = single_line(frame, cell, &metrics, bounds.size.width, window)
    else {
        return;
    };
    let padding = metrics.padding;
    let width = line.width;
    let align = match cell.style.align {
        HAlign::Left => HAlign::Left,
        HAlign::Center => HAlign::Center,
        HAlign::Right => HAlign::Right,
        HAlign::CenterContinuous => HAlign::Center,
        HAlign::General => match cell.kind {
            ValueKind::Number => HAlign::Right,
            ValueKind::Bool | ValueKind::Error => HAlign::Center,
            ValueKind::Text | ValueKind::Empty => HAlign::Left,
        },
    };
    let x = match align {
        HAlign::Right => bounds.origin.x + bounds.size.width - padding - width,
        HAlign::Center | HAlign::CenterContinuous => {
            bounds.origin.x + (bounds.size.width - width) / 2.0
        }
        HAlign::Left | HAlign::General => bounds.origin.x + padding,
    };
    let y = vertical_origin(cell.style.valign, bounds, line_height, frame.zoom);
    let needed = width + padding * 2.0;
    let clip_width = if needed > bounds.size.width && max_width > bounds.size.width {
        let spill_width = needed.min(max_width);
        let spill = Bounds::new(
            point(
                bounds.origin.x + bounds.size.width - px(1.0),
                bounds.origin.y,
            ),
            size(
                spill_width - bounds.size.width,
                bounds.size.height - px(1.0),
            ),
        );
        let background = cell.style.fill.map_or(frame.colors.background, rgb_to_hsla);
        window.paint_quad(fill(spill, background));
        spill_width
    } else {
        bounds.size.width
    };
    let clip = Bounds::new(
        bounds.origin,
        size(clip_width - px(1.0), bounds.size.height - px(1.0)),
    );
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        if let Err(error) = line.paint(point(x, y), line_height, TextAlign::Left, None, window, cx)
            && PaintFailure::CellText.first_occurrence()
        {
            tracing::warn!(%error, "failed to paint cell text");
        }
    });
}

fn paint_center_runs(
    frame: &Frame,
    columns: &Columns,
    rows: &Rows,
    origin: Point<Pixels>,
    merges: &[Range],
    window: &mut Window,
    cx: &mut App,
) {
    let editing = frame.editor.as_ref().map(|e| e.pos);
    let merged = |pos: CellPos| merges.iter().any(|m| m.contains(pos));
    for (row, runs) in frame.center_runs.rows() {
        let Some((y, h)) = rows.find(*row) else {
            continue;
        };
        let free = |col: ColIdx| {
            let pos = CellPos::new(*row, col);
            Some(pos) != editing
                && !merged(pos)
                && !frame
                    .cells
                    .get(&pos)
                    .is_some_and(|next| !next.text.is_empty())
        };
        for laid in runs {
            if is_rotated(&laid.starter) {
                continue;
            }
            let start = CellPos::new(*row, laid.run.start);
            if editing == Some(start) || merged(start) {
                continue;
            }
            if let Some(span) = run_span(laid, columns, frame.zoom, frame.frozen_cols, &free) {
                let band = rect(origin, 0.0, y, 0.0, h);
                paint_run_text(frame, &laid.starter, span, band, window, cx);
            }
        }
    }
}

// Where a run sits, in pixels from the grid's left edge: the whole run, which may start
// or end off screen, the part of it shown, and how far its text may spill past that part
// over empty neighbours on its own side of the freeze line.
#[derive(Clone, Copy, Debug)]
struct RunSpan {
    left: f32,
    width: f32,
    shown_left: f32,
    shown_right: f32,
    left_room: f32,
    right_room: f32,
}

fn run_span(
    laid: &LaidRun,
    columns: &Columns,
    zoom: f32,
    frozen_cols: u16,
    free: &impl Fn(ColIdx) -> bool,
) -> Option<RunSpan> {
    let first = columns
        .xs
        .partition_point(|(col, _, _)| *col < laid.run.start);
    let &(first_col, first_x, _) = columns.xs.get(first)?;
    if first_col > laid.run.end {
        return None;
    }
    let past = columns
        .xs
        .partition_point(|(col, _, _)| *col <= laid.run.end);
    let &(_, last_x, last_w) = columns.xs.get(past.checked_sub(1)?)?;
    let frozen = |col: ColIdx| col.get() < frozen_cols;
    let side = frozen(laid.run.start);
    let open = |&&(col, _, _): &&(ColIdx, f32, f32)| frozen(col) == side && free(col);
    let left_room = columns.xs[..first]
        .iter()
        .rev()
        .take_while(&open)
        .map(|&(_, _, w)| w)
        .sum();
    let right_room = columns.xs[past..]
        .iter()
        .take_while(&open)
        .map(|&(_, _, w)| w)
        .sum();
    Some(RunSpan {
        left: first_x - laid.width_before(first_col) * zoom,
        width: laid.width() * zoom,
        shown_left: first_x,
        shown_right: last_x + last_w,
        left_room,
        right_room,
    })
}

// The run's text is centred over the whole run, including the part scrolled off
// screen, and spills equally to both sides over empty neighbours. A neighbour with
// content stops the spill on that side and the text is cut there.
fn paint_run_text(
    frame: &Frame,
    starter: &GridCell,
    span: RunSpan,
    band: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let metrics = text_metrics(frame, starter);
    let Some((line, line_height)) = single_line(frame, starter, &metrics, px(span.width), window)
    else {
        return;
    };
    let text_width = f32::from(line.width);
    let text_left = span.left + (span.width - text_width) / 2.0;
    let left_use = (span.shown_left - text_left).max(0.0).min(span.left_room);
    let right_use = (text_left + text_width - span.shown_right)
        .max(0.0)
        .min(span.right_room);
    let at = |x: f32| point(band.origin.x + px(x), band.origin.y);
    let background = starter
        .style
        .fill
        .map_or(frame.colors.background, rgb_to_hsla);
    if left_use > 0.0 {
        let spill = size(px(left_use), band.size.height);
        window.paint_quad(fill(
            Bounds::new(at(span.shown_left - left_use), spill),
            background,
        ));
    }
    if right_use > 0.0 {
        let spill = size(px(right_use), band.size.height);
        window.paint_quad(fill(Bounds::new(at(span.shown_right), spill), background));
    }
    let clip_left = span.shown_left - left_use;
    let clip = Bounds::new(
        at(clip_left),
        size(
            px(span.shown_right + right_use - clip_left - 1.0),
            band.size.height - px(1.0),
        ),
    );
    let text_y = vertical_origin(starter.style.valign, band, line_height, frame.zoom);
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        if let Err(error) = line.paint(
            point(band.origin.x + px(text_left), text_y),
            line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) && PaintFailure::CellText.first_occurrence()
        {
            tracing::warn!(%error, "failed to paint cell text");
        }
    });
}

fn vertical_origin(valign: VAlign, bounds: Bounds<Pixels>, height: Pixels, zoom: f32) -> Pixels {
    match valign {
        VAlign::Top => bounds.origin.y + px(1.0 * zoom),
        VAlign::Center => bounds.origin.y + (bounds.size.height - height) / 2.0,
        VAlign::Bottom | VAlign::Justify | VAlign::Distributed => {
            bounds.origin.y + bounds.size.height - height - px(2.0 * zoom)
        }
    }
}

// How far a line that overflows its cell is scaled down to fit it, never above one.
fn shrink_scale(available: Pixels, shaped: Pixels) -> f32 {
    let shaped = f32::from(shaped);
    if shaped <= 0.0 {
        return 1.0;
    }
    (f32::from(available) / shaped).min(1.0)
}

fn wrap_align(cell: &GridCell) -> TextAlign {
    match cell.style.align {
        HAlign::Center | HAlign::CenterContinuous => TextAlign::Center,
        HAlign::Right => TextAlign::Right,
        HAlign::Left | HAlign::General => TextAlign::Left,
    }
}

fn shape_wrapped(
    frame: &Frame,
    cell: &GridCell,
    metrics: &TextMetrics,
    text: &SharedString,
    width: Pixels,
    window: &mut Window,
) -> Option<Vec<WrappedLine>> {
    let run = text_run(frame, cell, text.len(), metrics.color);
    let shaped =
        window
            .text_system()
            .shape_text(text.clone(), metrics.font_size, &[run], Some(width), None);
    match shaped {
        Ok(lines) => Some(lines.into_iter().collect()),
        Err(error) => {
            if PaintFailure::WrappedShape.first_occurrence() {
                tracing::warn!(%error, "failed to shape wrapped cell text");
            }
            None
        }
    }
}

// Wrapped text breaks at the cell width and stays inside the cell, as in Excel; lines
// that do not fit the row height are clipped.
fn paint_wrapped_text(
    frame: &Frame,
    cell: &GridCell,
    bounds: Bounds<Pixels>,
    metrics: &TextMetrics,
    window: &mut Window,
    cx: &mut App,
) {
    let (padding, line_height) = (metrics.padding, metrics.line_height);
    let width = (bounds.size.width - padding * 2.0).max(px(1.0));
    let text = shown_text(cell);
    let Some(lines) = shape_wrapped(frame, cell, metrics, &text, width, window) else {
        return;
    };
    let height = lines
        .iter()
        .map(|line| line.size(line_height).height)
        .fold(px(0.0), |total, h| total + h);
    let align = wrap_align(cell);
    let mut y = vertical_origin(cell.style.valign, bounds, height, frame.zoom);
    let clip = Bounds::new(
        bounds.origin,
        size(bounds.size.width - px(1.0), bounds.size.height - px(1.0)),
    );
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        for line in &lines {
            if y > bounds.origin.y + bounds.size.height {
                break;
            }
            let line_bottom = y + line.size(line_height).height;
            if line_bottom < bounds.origin.y {
                y = line_bottom;
                continue;
            }
            let origin = point(bounds.origin.x + padding, y);
            if let Err(error) = line.paint(
                origin,
                line_height,
                align,
                Some(Bounds::new(origin, size(width, line_height))),
                window,
                cx,
            ) && PaintFailure::WrappedText.first_occurrence()
            {
                tracing::warn!(%error, "failed to paint wrapped cell text");
            }
            y += line.size(line_height).height;
        }
    });
}

fn range_rect(
    range: Range,
    columns: &Columns,
    rows: &Rows,
    origin: Point<Pixels>,
) -> Option<Bounds<Pixels>> {
    let first_col = columns.xs.first()?;
    let last_col = columns.xs.last()?;
    let first_row = rows.ys.first()?;
    let last_row = rows.ys.last()?;
    if range.end.col < first_col.0 || range.start.col > last_col.0 {
        return None;
    }
    if range.end.row < first_row.0 || range.start.row > last_row.0 {
        return None;
    }
    let x0 = columns
        .starting_at(range.start.col)
        .map_or(first_col.1 - 2.0, |(x, _)| x);
    let x1 = columns
        .ending_at(range.end.col)
        .map_or(last_col.1 + last_col.2 + 2.0, |(x, w)| x + w);
    let y0 = rows
        .starting_at(range.start.row)
        .map_or(first_row.1 - 2.0, |(y, _)| y);
    let y1 = rows
        .ending_at(range.end.row)
        .map_or(last_row.1 + last_row.2 + 2.0, |(y, h)| y + h);
    (x1 > x0 && y1 > y0).then(|| rect(origin, x0, y0, x1 - x0, y1 - y0))
}

fn visible_extras(frame: &Frame, columns: &Columns, rows: &Rows) -> VisibleExtras {
    if frame.extra_selections.is_empty() {
        return VisibleExtras::default();
    }
    let visible_columns: Vec<ColIdx> = columns.xs.iter().map(|(col, _, _)| *col).collect();
    let visible_rows: Vec<RowIdx> = rows.ys.iter().map(|(row, _, _)| *row).collect();
    VisibleExtras::find(&frame.extra_selections, &visible_columns, &visible_rows)
}

fn paint_selection(
    frame: &Frame,
    extras: &VisibleExtras,
    columns: &Columns,
    rows: &Rows,
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let c = frame.colors;
    let z = frame.zoom;
    let body = Bounds::new(
        point(
            origin.x + px(frame.row_header * z),
            origin.y + px(frame.header_height * z),
        ),
        size(
            bounds.size.width - px(frame.row_header * z),
            bounds.size.height - px(frame.header_height * z),
        ),
    );
    window.with_content_mask(Some(ContentMask { bounds: body }), |window| {
        let border = if frame.focused { 2.0 } else { 1.0 };
        for extra in &extras.areas {
            if let Some(area) = range_rect(*extra, columns, rows, origin) {
                window.paint_quad(fill(area, c.selection));
                window.paint_quad(quad(
                    area,
                    px(0.0),
                    transparent_black(),
                    px(border),
                    c.accent,
                    BorderStyle::Solid,
                ));
            }
        }
        if let Some(area) = range_rect(frame.selection, columns, rows, origin) {
            if frame.selection.cell_count() > 1 {
                window.paint_quad(fill(area, c.selection));
            }
            window.paint_quad(quad(
                area,
                px(0.0),
                transparent_black(),
                px(border),
                c.accent,
                BorderStyle::Solid,
            ));
            // Only where it can be grabbed: the selection's own corner, not a clipped edge.
            let end = frame.selection.end;
            if frame.editor.is_none()
                && frame.extra_selections.is_empty()
                && columns.find(end.col).is_some()
                && rows.find(end.row).is_some()
            {
                let side = px(FILL_HANDLE * z);
                let corner = area.bottom_right() - point(side / 2.0, side / 2.0);
                window.paint_quad(quad(
                    Bounds::new(corner, size(side, side)),
                    px(0.0),
                    c.accent,
                    px(1.0),
                    c.background,
                    BorderStyle::Solid,
                ));
            }
        }
        if let Some(target) = frame.fill_target
            && target != frame.selection
            && let Some(area) = range_rect(target, columns, rows, origin)
        {
            window.paint_quad(quad(
                area,
                px(0.0),
                transparent_black(),
                px(1.0),
                c.frozen,
                BorderStyle::Dashed,
            ));
        }
        if let Some(active) = range_rect(Range::single(frame.active), columns, rows, origin) {
            window.paint_quad(quad(
                active,
                px(0.0),
                transparent_black(),
                px(2.0),
                c.accent,
                BorderStyle::Solid,
            ));
        }
        for (index, reference) in frame.formula_refs.iter().enumerate() {
            if let Some(area) = range_rect(*reference, columns, rows, origin) {
                let color: Hsla = rgb(REFERENCE_COLORS[index % REFERENCE_COLORS.len()]).into();
                window.paint_quad(fill(area, color.opacity(0.08)));
                window.paint_quad(quad(
                    area,
                    px(0.0),
                    transparent_black(),
                    px(2.0),
                    color,
                    BorderStyle::Solid,
                ));
            }
        }
        for marquee in frame.marquee.iter() {
            let Some(area) = range_rect(*marquee, columns, rows, origin) else {
                continue;
            };
            // The copied range is usually also the selection, whose solid accent border
            // would hide accent dashes, so the ants alternate foreground over background.
            window.paint_quad(quad(
                area,
                px(0.0),
                transparent_black(),
                px(2.0),
                c.background,
                BorderStyle::Solid,
            ));
            window.paint_quad(quad(
                area,
                px(0.0),
                transparent_black(),
                px(2.0),
                c.foreground,
                BorderStyle::Dashed,
            ));
        }
        if let Some(pending) = frame.pending
            && let Some(area) = range_rect(pending, columns, rows, origin)
        {
            let amber: Hsla = rgb(PENDING_COLOR).into();
            window.paint_quad(fill(area, amber.opacity(0.18)));
            window.paint_quad(quad(
                area,
                px(0.0),
                transparent_black(),
                px(2.0),
                amber,
                BorderStyle::Dashed,
            ));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_headers(
    frame: &Frame,
    extras: &VisibleExtras,
    columns: &Columns,
    rows: &Rows,
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let c = frame.colors;
    let z = frame.zoom;
    let header_h = frame.header_height * z;
    let header_w = frame.row_header * z;
    window.paint_quad(fill(
        rect(origin, 0.0, 0.0, f32::from(bounds.size.width), header_h),
        c.header,
    ));
    window.paint_quad(fill(
        rect(origin, 0.0, 0.0, header_w, f32::from(bounds.size.height)),
        c.header,
    ));
    let font_size = px(12.0 * z);
    let sel = frame.selection;
    let blue_rows = frame.filter.as_deref().and_then(FilterBar::blue_rows);
    for (index, (col, x, w)) in columns.xs.iter().enumerate() {
        // Hidden columns have no width and no label.
        if *w <= 0.0 {
            continue;
        }
        let active = (sel.start.col..=sel.end.col).contains(col) || extras.covers_column(index);
        let area = rect(origin, *x, 0.0, *w, header_h);
        let text_color = if active {
            window.paint_quad(fill(area, c.header_active));
            c.header_active_text
        } else {
            c.header_text
        };
        window.paint_quad(fill(
            rect(origin, x + w - 1.0, 0.0, 1.0, header_h),
            c.header_line,
        ));
        centered_label(
            &col.letters(),
            area,
            font_size,
            line_height,
            text_color,
            frame,
            window,
            cx,
        );
    }
    for (index, (row, y, h)) in rows.ys.iter().enumerate() {
        if *h <= 0.0 {
            continue;
        }
        let active = (sel.start.row..=sel.end.row).contains(row) || extras.covers_row(index);
        let area = rect(origin, 0.0, *y, header_w, *h);
        let text_color = if active {
            window.paint_quad(fill(area, c.header_active));
            c.header_active_text
        } else if blue_rows.is_some_and(|(first, last)| (first..=last).contains(row)) {
            c.button.filter_blue
        } else {
            c.header_text
        };
        window.paint_quad(fill(
            rect(origin, 0.0, y + h - 1.0, header_w, 1.0),
            c.header_line,
        ));
        centered_label(
            &row.to_string(),
            area,
            font_size,
            line_height,
            text_color,
            frame,
            window,
            cx,
        );
    }
    window.paint_quad(fill(
        rect(
            origin,
            0.0,
            header_h - 1.0,
            f32::from(bounds.size.width),
            1.0,
        ),
        c.header_line,
    ));
    window.paint_quad(fill(
        rect(
            origin,
            header_w - 1.0,
            0.0,
            1.0,
            f32::from(bounds.size.height),
        ),
        c.header_line,
    ));
    window.paint_quad(fill(rect(origin, 0.0, 0.0, header_w, header_h), c.header));
}

#[allow(clippy::too_many_arguments)]
fn centered_label(
    text: &str,
    area: Bounds<Pixels>,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) {
    let run = TextRun {
        len: text.len(),
        font: font(frame.font.clone()),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(text.to_string()),
        font_size,
        &[run],
        None,
    );
    let x = area.origin.x + (area.size.width - line.width) / 2.0;
    let y = area.origin.y + (area.size.height - line_height) / 2.0;
    if let Err(error) = line.paint(point(x, y), line_height, TextAlign::Left, None, window, cx)
        && PaintFailure::HeaderLabel.first_occurrence()
    {
        tracing::warn!(%error, "failed to paint header label");
    }
}

fn paint_editor(
    frame: &Frame,
    editor: &Editor,
    columns: &Columns,
    rows: &Rows,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let c = frame.colors;
    let Some(area) = range_rect(Range::single(editor.pos), columns, rows, bounds.origin) else {
        return;
    };
    let font_size = px(BASE_FONT_SIZE * frame.zoom);
    let line_height = font_size * 1.3;
    let margin = px(2.0 * frame.zoom);
    // The scrollbar is painted over the last strip of the grid.
    let visible = bounds.origin.y + bounds.size.height - px(THICKNESS) - area.origin.y;
    let room = visible - margin * 2.0;
    let total = editor.text.split('\n').count();
    let caret_line = editor_lines::line_index(&editor.text, editor.caret);
    let shown = editor_lines::shown_lines(total, caret_line, (room / line_height) as usize);
    let lines: Vec<ShapedLine> = editor
        .text
        .split('\n')
        .skip(shown.start)
        .take(shown.len())
        .map(|text| {
            let run = TextRun {
                len: text.len(),
                font: font(frame.font.clone()),
                color: c.foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(
                SharedString::from(text.to_string()),
                font_size,
                &[run],
                None,
            )
        })
        .collect();
    let padding = px(CELL_PADDING * frame.zoom);
    let text_width = lines
        .iter()
        .map(|line| line.width)
        .fold(px(0.0), |widest, width| widest.max(width));
    let width = (text_width + padding * 3.0).max(area.size.width);
    let text_height = line_height * lines.len() as f32 + margin * 2.0;
    // The text sits at the bottom of the box: one as tall as a cell that runs past the grid would
    // leave it, and the caret, out of sight.
    let height = text_height.max(area.size.height.min(visible));
    let editor_area = Bounds::new(area.origin, size(width, height));
    window.paint_quad(quad(
        editor_area,
        px(0.0),
        c.background,
        px(2.0),
        c.accent,
        BorderStyle::Solid,
    ));
    let top = editor_area.origin.y + height - line_height * lines.len() as f32 - margin;
    for (index, line) in lines.iter().enumerate() {
        let text_origin = point(
            editor_area.origin.x + padding,
            top + line_height * index as f32,
        );
        if let Err(error) = line.paint(text_origin, line_height, TextAlign::Left, None, window, cx)
            && PaintFailure::EditorText.first_occurrence()
        {
            tracing::warn!(%error, "failed to paint editor text");
        }
    }
    let caret_line = caret_line - shown.start;
    let caret_in_line = editor.caret - editor_lines::line_start(&editor.text, editor.caret);
    let caret_x = editor_area.origin.x + padding + lines[caret_line].x_for_index(caret_in_line);
    let caret_color = match editor.mode {
        EditMode::Enter => c.foreground,
        EditMode::Edit => c.accent,
    };
    window.paint_quad(fill(
        Bounds::new(
            point(caret_x, top + line_height * caret_line as f32),
            size(px(1.5), line_height),
        ),
        caret_color,
    ));
}

#[cfg(test)]
mod tests {
    use super::{
        BorderPalette, BorderedCell, Columns, HeaderSize, PixelRect, Rows, angled_degrees,
        first_visible_line, for_each_border_stroke, is_rotated, is_stacked, lifted_red_text,
        overflows_right, range_rect, red_text_lift, run_span, shrink_scale, stacked_column_offset,
        visible_note_marks,
    };
    use crate::center_runs::{CenterRun, RunRows, StartedRun};
    use crate::grid::GridCell;
    use crate::layout::Layout;
    use gpui_kit::{Hsla, point, px, rgb};
    use std::collections::HashSet;
    use zenkai_types::{
        BorderColors, CellPos, CellStyle, ColIdx, HAlign, Range, Rgb, Rotation, RowIdx, ValueKind,
    };

    #[test]
    fn red_text_is_lifted_to_the_exact_colours_only_on_a_dark_sheet() {
        assert_eq!(red_text_lift(false, false), None);
        assert_eq!(red_text_lift(false, true), None);
        assert_eq!(red_text_lift(true, false), Some(rgb(0xD6_5A_5A).into()));
        assert_eq!(red_text_lift(true, true), Some(rgb(0xFF_80_80).into()));
    }

    #[test]
    fn only_excels_dark_red_without_a_fill_takes_the_lift() {
        let lift = red_text_lift(true, false);
        let dark_red = Some(Rgb(0x9C_00_06));
        assert_eq!(lifted_red_text(lift, dark_red, None), lift);
        assert_eq!(lifted_red_text(lift, dark_red, Some(Rgb(0xFF_C7_CE))), None);
        assert_eq!(lifted_red_text(lift, Some(Rgb(0x9C_00_07)), None), None);
        assert_eq!(lifted_red_text(lift, None, None), None);
        assert_eq!(lifted_red_text(None, dark_red, None), None);
    }

    #[test]
    fn red_text_is_lifted_only_on_a_dark_sheet() {
        assert_eq!(red_text_lift(false, false), None);
        assert_eq!(red_text_lift(false, true), None);
        let dark = red_text_lift(true, false).unwrap();
        let contrast = red_text_lift(true, true).unwrap();
        assert_ne!(dark, contrast);
    }

    const HEADER: HeaderSize = HeaderSize {
        height: 20.0,
        width: 44.0,
    };

    fn cell_area(x: f32) -> PixelRect {
        PixelRect {
            x,
            y: 20.0,
            w: 100.0,
            h: 20.0,
        }
    }

    fn right_side_color(color: Option<Rgb>, lift: Option<Hsla>) -> Hsla {
        let style = CellStyle {
            border_right: true,
            border_colors: BorderColors {
                right: color,
                ..BorderColors::default()
            },
            ..CellStyle::default()
        };
        let cell = BorderedCell {
            style: &style,
            area: cell_area(44.0),
        };
        let mut painted = Vec::new();
        for_each_border_stroke(
            [cell].into_iter(),
            HEADER,
            BorderPalette {
                foreground: rgb(0xEE_EE_EE).into(),
                lift,
            },
            |stroke| painted.push(stroke.color),
        );
        painted[0]
    }

    #[test]
    fn a_border_with_a_colour_is_drawn_in_it_and_one_without_follows_the_theme() {
        assert_eq!(
            right_side_color(Some(Rgb(0xFF_00_00)), None),
            rgb(0xFF_00_00).into()
        );
        assert_eq!(right_side_color(None, None), rgb(0xEE_EE_EE).into());
    }

    #[test]
    fn a_border_saved_as_black_stays_automatic_like_text() {
        assert_eq!(right_side_color(Some(Rgb(0)), None), rgb(0xEE_EE_EE).into());
    }

    #[test]
    fn excels_red_border_takes_the_dark_sheet_lift_only_when_there_is_one() {
        let dark_red = Some(Rgb(0x9C_00_06));
        let lift = red_text_lift(true, false);
        assert_eq!(right_side_color(dark_red, lift), lift.unwrap());
        assert_eq!(right_side_color(dark_red, None), rgb(0x9C_00_06).into());
    }

    // A1 draws a red right side on the pixel B1's automatic left side also covers.
    #[test]
    fn a_coloured_side_is_not_covered_by_the_neighbours_automatic_side() {
        let red = Rgb(0xFF_00_00);
        let a1 = CellStyle {
            border_right: true,
            border_colors: BorderColors {
                right: Some(red),
                ..BorderColors::default()
            },
            ..CellStyle::default()
        };
        let b1 = CellStyle {
            border_left: true,
            ..CellStyle::default()
        };
        let cells = [(&a1, 44.0), (&b1, 144.0)].map(|(style, x)| BorderedCell {
            style,
            area: cell_area(x),
        });
        let foreground = rgb(0xEE_EE_EE).into();
        let mut painted = Vec::new();
        for_each_border_stroke(
            cells.into_iter(),
            HEADER,
            BorderPalette {
                foreground,
                lift: None,
            },
            |stroke| painted.push((stroke.line.x, stroke.color)),
        );
        let shared_pixel = 143.0;
        let on_pixel: Vec<_> = painted.iter().filter(|(x, _)| *x == shared_pixel).collect();
        assert_eq!(on_pixel.len(), 2, "both cells draw the shared pixel");
        assert_eq!(
            on_pixel.last().map(|(_, color)| *color),
            Some(rgb(0xFF_00_00).into())
        );
    }

    fn row(index: u32) -> RowIdx {
        RowIdx::clamped(i64::from(index))
    }

    fn col(index: u16) -> ColIdx {
        ColIdx::clamped(i64::from(index))
    }

    // Scrolled.html: the run B2:G2 holds its text in B2, and the sheet is scrolled to E.
    fn scrolled_to_e(start: u16, end: u16) -> (RunRows, Columns) {
        let mut layout = Layout::default();
        for index in 0..16 {
            layout.set_col_width(col(index), 100.0);
        }
        let started = StartedRun {
            run: CenterRun {
                row: row(1),
                start: col(start),
                end: col(end),
            },
            starter: GridCell {
                text: "Quarterly results".into(),
                kind: ValueKind::Text,
                style: CellStyle {
                    align: HAlign::CenterContinuous,
                    ..CellStyle::default()
                },
                number_as_text: false,
            },
        };
        let columns = Columns {
            xs: (4..12)
                .map(|index| (col(index), 44.0 + 100.0 * f32::from(index - 4), 100.0))
                .collect(),
        };
        (RunRows::new(vec![started], &layout), columns)
    }

    #[test]
    fn a_run_whose_first_cell_is_scrolled_off_still_paints_centred_on_the_whole_run() {
        let (runs, columns) = scrolled_to_e(1, 6);
        let (_, laid) = runs.rows().next().unwrap();
        assert_eq!(laid[0].starter.text.as_ref(), "Quarterly results");
        let span = run_span(&laid[0], &columns, 1.0, 0, &|_| true).unwrap();
        assert_eq!(span.left, 44.0 - 300.0);
        assert_eq!(span.width, 600.0);
        assert_eq!(span.left + span.width / 2.0, 44.0);
        assert_eq!((span.shown_left, span.shown_right), (44.0, 344.0));
        assert_eq!((span.left_room, span.right_room), (0.0, 500.0));
    }

    #[test]
    fn zoom_scales_the_part_of_the_run_scrolled_off() {
        let (runs, columns) = scrolled_to_e(1, 6);
        let (_, laid) = runs.rows().next().unwrap();
        let span = run_span(&laid[0], &columns, 2.0, 0, &|_| true).unwrap();
        assert_eq!(span.left, 44.0 - 600.0);
        assert_eq!(span.width, 1_200.0);
    }

    #[test]
    fn a_neighbour_with_content_stops_the_spill_on_its_side() {
        let (runs, columns) = scrolled_to_e(5, 6);
        let (_, laid) = runs.rows().next().unwrap();
        let span = run_span(&laid[0], &columns, 1.0, 0, &|c| c != col(8)).unwrap();
        assert_eq!((span.left_room, span.right_room), (100.0, 100.0));
    }

    #[test]
    fn a_run_entirely_left_of_the_screen_has_no_span() {
        let (runs, columns) = scrolled_to_e(1, 3);
        let (_, laid) = runs.rows().next().unwrap();
        assert!(run_span(&laid[0], &columns, 1.0, 0, &|_| true).is_none());
    }

    #[test]
    fn a_range_inside_a_hidden_gap_has_no_rectangle() {
        let columns = Columns {
            xs: vec![(ColIdx::default(), 40.0, 64.0)],
        };
        let rows = Rows {
            ys: vec![
                (row(0), 24.0, 20.0),
                (row(1), 44.0, 20.0),
                (row(1_000_001), 64.0, 20.0),
            ],
        };
        let origin = point(px(0.0), px(0.0));
        let corner = |first, last| {
            Range::new(
                CellPos::new(row(first), ColIdx::default()),
                CellPos::new(row(last), ColIdx::default()),
            )
        };
        assert!(range_rect(corner(2, 1_000_000), &columns, &rows, origin).is_none());
        assert!(range_rect(corner(1, 1_000_001), &columns, &rows, origin).is_some());
    }

    #[test]
    fn a_whole_column_or_row_has_a_rectangle_over_the_visible_part_only() {
        let columns = Columns {
            xs: vec![
                (ColIdx::default(), 40.0, 64.0),
                (ColIdx::clamped(1), 104.0, 64.0),
            ],
        };
        let rows = Rows {
            ys: vec![(row(5), 24.0, 20.0), (row(6), 44.0, 20.0)],
        };
        let origin = point(px(0.0), px(0.0));
        let whole_column = Range::new(
            CellPos::new(RowIdx::default(), ColIdx::clamped(1)),
            CellPos::new(RowIdx::LAST, ColIdx::clamped(1)),
        );
        let area = range_rect(whole_column, &columns, &rows, origin).unwrap();
        assert_eq!(f32::from(area.origin.x), 104.0);
        assert_eq!(f32::from(area.size.width), 64.0);
        assert!(f32::from(area.origin.y + area.size.height) <= 64.0 + 2.0);
        let whole_row = Range::new(
            CellPos::new(row(6), ColIdx::default()),
            CellPos::new(row(6), ColIdx::LAST),
        );
        let area = range_rect(whole_row, &columns, &rows, origin).unwrap();
        assert_eq!(f32::from(area.origin.y), 44.0);
        assert!(f32::from(area.origin.x + area.size.width) <= 168.0 + 2.0);
    }

    #[test]
    fn rotated_text_never_spills_right() {
        let text = |rotation| GridCell {
            text: "Region".into(),
            kind: ValueKind::Text,
            style: CellStyle {
                rotation,
                ..CellStyle::default()
            },
            number_as_text: false,
        };
        assert!(overflows_right(&text(Rotation::Off)));
        assert!(overflows_right(&text(Rotation::Kept(200))));
        for rotation in [
            Rotation::Degrees(45),
            Rotation::Degrees(-45),
            Rotation::Degrees(90),
            Rotation::Degrees(-90),
            Rotation::Stacked,
        ] {
            assert!(is_rotated(&text(rotation)), "{rotation:?}");
            assert!(!overflows_right(&text(rotation)), "{rotation:?}");
        }
        assert!(!is_rotated(&text(Rotation::Off)));
        assert!(!is_rotated(&text(Rotation::Kept(200))));
        assert!(!is_stacked(&text(Rotation::Degrees(45))));
        assert!(is_stacked(&text(Rotation::Stacked)));
        assert_eq!(angled_degrees(&text(Rotation::Degrees(-45))), Some(-45));
        assert_eq!(angled_degrees(&text(Rotation::Stacked)), None);
        assert_eq!(angled_degrees(&text(Rotation::Kept(200))), None);
    }

    #[test]
    fn shrink_scale_fits_at_full_size_and_scales_down_without_a_minimum() {
        assert_eq!(shrink_scale(px(100.0), px(50.0)), 1.0);
        assert_eq!(shrink_scale(px(100.0), px(100.0)), 1.0);
        assert_eq!(shrink_scale(px(50.0), px(200.0)), 0.25);
        assert_eq!(shrink_scale(px(12.0), px(96.0)), 0.125);
        assert_eq!(shrink_scale(px(100.0), px(0.0)), 1.0);
    }

    #[test]
    fn stacked_lines_go_from_left_to_right_around_the_centre_of_the_cell() {
        let offsets = |columns| -> Vec<f32> {
            (0..columns)
                .map(|index| f32::from(stacked_column_offset(index, columns, px(10.0))))
                .collect()
        };
        assert_eq!(offsets(1), [0.0]);
        assert_eq!(offsets(2), [-5.0, 5.0]);
        assert_eq!(offsets(3), [-10.0, 0.0, 10.0]);
    }

    #[test]
    fn stacked_text_skips_the_lines_above_the_cell_before_shaping_them() {
        assert_eq!(first_visible_line(50.0, 40.0, 10.0), 0);
        assert_eq!(first_visible_line(40.0, 40.0, 10.0), 0);
        assert_eq!(first_visible_line(0.0, 100.0, 10.0), 9);
        assert_eq!(first_visible_line(-25.0, 100.0, 10.0), 12);
        assert_eq!(first_visible_line(-20_000.0, 0.0, 13.0), 1538);
        assert_eq!(first_visible_line(0.0, 100.0, 0.0), 0);
    }

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    #[test]
    fn note_marks_show_on_visible_cells_and_skip_hidden_rows_and_columns() {
        let mut layout = Layout::default();
        layout.set_row_height(row(1), 0.0);
        layout.set_col_width(col(1), 0.0);
        let columns = Columns {
            xs: vec![
                (col(0), 48.0, 64.0),
                (col(1), 112.0, 0.0),
                (col(2), 112.0, 64.0),
            ],
        };
        let rows = Rows {
            ys: vec![
                (row(0), 22.0, 20.0),
                (row(1), 42.0, 0.0),
                (row(2), 42.0, 20.0),
            ],
        };
        let marks: HashSet<CellPos> = [pos("A1"), pos("A2"), pos("B1"), pos("C3")]
            .into_iter()
            .collect();
        let drawn = visible_note_marks(&marks, &columns, &rows, &[], &layout, 0, 0);
        let cells: HashSet<CellPos> = drawn.into_iter().map(|(at, _)| at).collect();
        assert_eq!(cells, [pos("A1"), pos("C3")].into_iter().collect());
    }

    #[test]
    fn note_mark_on_a_merged_area_sits_on_the_top_right_of_the_whole_area() {
        let layout = Layout::default();
        let columns = Columns {
            xs: vec![
                (col(0), 48.0, 64.0),
                (col(1), 112.0, 64.0),
                (col(2), 176.0, 64.0),
            ],
        };
        let rows = Rows {
            ys: vec![(row(0), 22.0, 20.0), (row(1), 42.0, 20.0)],
        };
        let merge = Range::parse_a1("A1:C2").unwrap();
        let marks: HashSet<CellPos> = [pos("A1")].into_iter().collect();
        let drawn = visible_note_marks(&marks, &columns, &rows, &[merge], &layout, 0, 0);
        assert_eq!(
            drawn,
            vec![(
                pos("A1"),
                PixelRect {
                    x: 48.0,
                    y: 22.0,
                    w: 192.0,
                    h: 40.0,
                },
            )]
        );
    }

    #[test]
    fn note_mark_on_a_non_first_cell_of_a_merged_area_shows_on_the_whole_area() {
        let layout = Layout::default();
        let columns = Columns {
            xs: vec![
                (col(0), 48.0, 64.0),
                (col(1), 112.0, 64.0),
                (col(2), 176.0, 64.0),
            ],
        };
        let rows = Rows {
            ys: vec![(row(0), 22.0, 20.0), (row(1), 42.0, 20.0)],
        };
        let merge = Range::parse_a1("A1:C2").unwrap();
        let area = PixelRect {
            x: 48.0,
            y: 22.0,
            w: 192.0,
            h: 40.0,
        };
        let inner_only: HashSet<CellPos> = [pos("B2")].into_iter().collect();
        assert_eq!(
            visible_note_marks(&inner_only, &columns, &rows, &[merge], &layout, 0, 0),
            vec![(pos("B2"), area)]
        );
        let both: HashSet<CellPos> = [pos("A1"), pos("B2")].into_iter().collect();
        assert_eq!(
            visible_note_marks(&both, &columns, &rows, &[merge], &layout, 0, 0),
            vec![(pos("A1"), area)]
        );
    }

    #[test]
    fn note_mark_on_a_merged_area_hides_when_its_corner_is_scrolled_off_or_hidden() {
        let mut layout = Layout::default();
        let merge = Range::parse_a1("A1:C2").unwrap();
        let marks: HashSet<CellPos> = [pos("A1")].into_iter().collect();
        let scrolled_columns = Columns {
            xs: vec![(col(0), 48.0, 64.0), (col(1), 112.0, 64.0)],
        };
        let rows = Rows {
            ys: vec![(row(0), 22.0, 20.0), (row(1), 42.0, 20.0)],
        };
        assert!(
            visible_note_marks(&marks, &scrolled_columns, &rows, &[merge], &layout, 0, 0)
                .is_empty()
        );
        layout.set_col_width(col(2), 0.0);
        let drawn = visible_note_marks(&marks, &scrolled_columns, &rows, &[merge], &layout, 0, 0);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].1.x + drawn[0].1.w, 176.0);
        layout.set_row_height(row(0), 0.0);
        layout.set_row_height(row(1), 0.0);
        let hidden_rows = Rows {
            ys: vec![(row(0), 22.0, 0.0), (row(1), 22.0, 0.0)],
        };
        assert!(
            visible_note_marks(
                &marks,
                &scrolled_columns,
                &hidden_rows,
                &[merge],
                &layout,
                0,
                0
            )
            .is_empty()
        );
    }

    #[test]
    fn note_marks_skip_cells_scrolled_under_frozen_panes_and_keep_frozen_cells() {
        let layout = Layout::default();
        let columns = Columns {
            xs: vec![
                (col(0), 48.0, 64.0),
                (col(3), 112.0, 64.0),
                (col(4), 176.0, 64.0),
            ],
        };
        let rows = Rows {
            ys: vec![
                (row(0), 22.0, 20.0),
                (row(5), 42.0, 20.0),
                (row(6), 62.0, 20.0),
            ],
        };
        let marks: HashSet<CellPos> = [
            pos("A1"),
            pos("A3"),
            pos("B1"),
            pos("C3"),
            pos("D1"),
            pos("A6"),
            pos("D6"),
        ]
        .into_iter()
        .collect();
        let drawn = visible_note_marks(&marks, &columns, &rows, &[], &layout, 1, 1);
        let cells: HashSet<CellPos> = drawn.into_iter().map(|(at, _)| at).collect();
        assert_eq!(
            cells,
            [pos("A1"), pos("D1"), pos("A6"), pos("D6")]
                .into_iter()
                .collect()
        );
    }
}
