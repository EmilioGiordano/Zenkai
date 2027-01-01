use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::{IconName, IconNamed};
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_types::{CellPos, CellStyle, ColIdx, LineAxis, Range, RowIdx, SheetZoom, ValueKind};

use crate::actions::*;
use crate::autocomplete;
use crate::cell_cache;
use crate::center_runs::{RunRows, RunsWindow, StartedRun};
use crate::editor_lines;
use crate::fill_handle::{self, FillFeedback, FillGesture};
use crate::filter_button::{self, FilterBar, Rect as ButtonRect};
use crate::formula_refs;
use crate::header_select::{Areas, Line, Press, spans_all_columns, spans_all_rows};
use crate::layout::Layout;
use crate::paint::{self, Colors, Frame, HighContrast, NoteColors};
use crate::scrollbar::{self, Axis, Bar, BarHit, Scroll, THICKNESS, Track};
use crate::suggestion_placement::{self as placement, Rect, Request};

mod edge_drag;

use edge_drag::{Edge, EdgeDrag};
pub use edge_drag::{LineResize, SizeTip};

pub const HEADER_HEIGHT: f32 = 22.0;
const MIN_ROW_HEADER_WIDTH: f32 = 48.0;

// Wide enough for the largest row number in view, as Excel widens its row headers.
pub fn row_header_width(last_visible_row: RowIdx) -> f32 {
    let digits = (last_visible_row.get() + 1).to_string().len() as f32;
    MIN_ROW_HEADER_WIDTH.max(digits * 8.0 + 14.0)
}

// What the sheet's View settings hide; the default hides nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hidden {
    pub gridlines: bool,
    pub headings: bool,
}

// The room the column letters and row numbers take; hidden headings give all of it back.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Headers {
    height: f32,
    width: f32,
}

impl Headers {
    fn of(hidden: Hidden, last_visible_row: RowIdx) -> Headers {
        if hidden.headings {
            Headers {
                height: 0.0,
                width: 0.0,
            }
        } else {
            Headers {
                height: HEADER_HEIGHT,
                width: row_header_width(last_visible_row),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    Corner,
    RowHeader,
    ColHeader,
    Body,
}

fn region_at(x: f32, y: f32, headers: Headers) -> Region {
    match (x < headers.width, y < headers.height) {
        (true, true) => Region::Corner,
        (true, false) => Region::RowHeader,
        (false, true) => Region::ColHeader,
        (false, false) => Region::Body,
    }
}

// The size of the scrolling pane in unzoomed units, inside the frozen panes and the bars.
fn pane_extent(bounds: (f32, f32), zoom: f32, headers: Headers, frozen: (f32, f32)) -> (f32, f32) {
    let bar = THICKNESS / zoom;
    let width = (bounds.0 / zoom - headers.width - frozen.0 - bar).max(0.0);
    let height = (bounds.1 / zoom - headers.height - frozen.1 - bar).max(0.0);
    (width, height)
}

// A file may hold 10 %, but its cells would be some 25 times those of 50 %, all read on the UI
// thread. The sheet is drawn at this floor and its file keeps the zoom it has.
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 4.0;

fn drawn_zoom(zoom: SheetZoom) -> f32 {
    zoom.factor().clamp(MIN_ZOOM, MAX_ZOOM)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridCell {
    pub text: SharedString,
    pub kind: ValueKind,
    pub style: CellStyle,
    // A number stored as text, read from the visible-range cache: never the engine.
    pub number_as_text: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    Enter,
    Edit,
}

#[derive(Clone, Debug)]
pub struct Editor {
    pub pos: CellPos,
    pub text: String,
    pub caret: usize,
    pub mode: EditMode,
    pub point: Option<PointRef>,
    // The text of the cell when its line ends are not the ones being edited.
    stored: Option<String>,
    // Leaving the cell with this text enters nothing.
    left_as: Option<String>,
    // The text of the cell, when the edit opened on it and not by typing over it.
    opened_as: Option<String>,
}

// What leaving the editor would write: `text` typed at `pos`, or in every cell of `filled`.
#[derive(Clone, Debug)]
pub struct Entry {
    pub pos: CellPos,
    pub text: String,
    pub filled: Option<Vec<Range>>,
}

// Whether the owner of the grid can write the entry; when it cannot, the editor stays open. It
// is called while the grid is being updated, so it must not read the grid.
pub type EntryCheck = Rc<dyn Fn(&Entry, &App) -> bool>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointRef {
    pub anchor: CellPos,
    pub corner: CellPos,
    pub text_start: usize,
}

impl Editor {
    fn insert(&mut self, text: &str) {
        self.text.insert_str(self.caret, text);
        self.caret += text.len();
        self.point = None;
    }

    fn insert_reference(&mut self, anchor: CellPos, corner: CellPos) {
        let text_start = self
            .point
            .map_or(self.text.len(), |p| p.text_start)
            .min(self.text.len());
        self.text.truncate(text_start);
        self.text
            .push_str(&formula_refs::reference_text(anchor, corner));
        self.caret = self.text.len();
        self.point = Some(PointRef {
            anchor,
            corner,
            text_start,
        });
    }

    // An edit that changes nothing gives back the line ends the cell had.
    fn into_text(self) -> String {
        match self.stored {
            Some(stored) if stored.replace("\r\n", "\n") == self.text => stored,
            _ => self.text,
        }
    }

    fn is_unchanged(&self) -> bool {
        self.left_as.as_ref() == Some(&self.text)
    }

    fn can_point(&self) -> bool {
        self.mode == EditMode::Enter
            && (self.point.is_some() || formula_refs::accepts_reference(&self.text, self.caret))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub active: CellPos,
    pub corner: CellPos,
}

impl Selection {
    pub fn range(&self) -> Range {
        Range::new(self.active, self.corner)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ViewState {
    pub selection: Selection,
    pub top: RowIdx,
    pub left: ColIdx,
}

#[derive(Clone, Debug)]
pub enum GridEvent {
    SelectionChanged,
    ViewportChanged,
    ZoomChanged,
    EditRequested(CellPos),
    EditChanged,
    Commit {
        pos: CellPos,
        text: String,
    },
    Jump {
        direction: Direction,
        extend: bool,
    },
    ClearRequested(Vec<Range>),
    EndRequested {
        extend: bool,
    },
    LinesResized {
        resize: LineResize,
        areas: Vec<Range>,
    },
    FillRequested {
        source: Range,
        target: Range,
        gesture: FillGesture,
    },
    FillDownRequested {
        source: Range,
        gesture: FillGesture,
    },
    FillFeedbackChanged,
    EntryRefused(Entry),
    CommitToSelection {
        pos: CellPos,
        text: String,
        ranges: Vec<Range>,
    },
    AutoFitRequested {
        axis: LineAxis,
        areas: Vec<Range>,
    },
    FilterButton(ColIdx),
    FormatPainterPaint(Range),
    FormatPainterCancelled,
    NoteHoverChanged(Option<CellPos>),
    NoteHoverDismissed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PainterMode {
    #[default]
    Off,
    Armed,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaintDrag {
    Cells,
    Rows(RowIdx),
    Cols(ColIdx),
    All,
}

fn painter_badge_origin(
    mode: PainterMode,
    pointer: (f32, f32),
    size: (f32, f32),
    resize_edge: bool,
) -> Option<(f32, f32)> {
    if mode == PainterMode::Off || resize_edge {
        return None;
    }
    let (x, y) = pointer;
    let (w, h) = size;
    let content_w = (w - THICKNESS).max(0.0);
    let content_h = (h - THICKNESS).max(0.0);
    if x < 0.0 || y < 0.0 || x >= content_w || y >= content_h {
        return None;
    }
    let threshold = match mode {
        PainterMode::Off => return None,
        PainterMode::Armed => 31.0,
        PainterMode::Locked => 37.0,
    };
    let left = if x > w - threshold { x - 31.0 } else { x + 9.0 }.max(0.0);
    let top = if y > h - threshold { y - 31.0 } else { y + 9.0 }.max(0.0);
    Some((left, top))
}

// What the last right click landed on, which tells the context menu to build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuTarget {
    #[default]
    Cells,
    RowHeader,
    ColumnHeader,
}

const RESIZE_GRIP: f32 = 4.0;
const MIN_COLUMN_WIDTH: f32 = 8.0;
const MIN_ROW_HEIGHT: f32 = 4.0;

#[derive(Default)]
struct Suggestion {
    highlighted: usize,
    first: Cell<usize>,
}

impl Suggestion {
    fn reset(&mut self) {
        self.highlighted = 0;
        self.first.set(0);
    }
}

pub struct Grid {
    label: SharedString,
    focus: FocusHandle,
    layout: Arc<Layout>,
    cells: Rc<HashMap<CellPos, GridCell>>,
    center_runs: Rc<RunRows>,
    top: RowIdx,
    left: ColIdx,
    shown_rows: Vec<RowIdx>,
    shown_cols: Vec<ColIdx>,
    bounds: Bounds<Pixels>,
    selection: Selection,
    extra_ranges: Arc<[Range]>,
    editor: Option<Editor>,
    entry_check: Option<EntryCheck>,
    zoom: f32,
    dragging: bool,
    marquee: Arc<[Range]>,
    header_drag: Option<Line>,
    pending: Option<Range>,
    review_marks: Rc<HashSet<CellPos>>,
    note_marks: Rc<HashSet<CellPos>>,
    note_outline: Option<CellPos>,
    hovered_note: Option<CellPos>,
    tab_start: Option<ColIdx>,
    frozen_rows: u32,
    frozen_cols: u16,
    hidden: Hidden,
    merges: Rc<Vec<Range>>,
    last_paint: Rc<Cell<Duration>>,
    active_formula: SharedString,
    active_note_description: SharedString,
    active_description: SharedString,
    edge_drag: Option<EdgeDrag>,
    resize_hover: Option<Edge>,
    size_tip: Option<SizeTip>,
    fill_target: Option<Range>,
    fill_hover: bool,
    fill_gesture: FillGesture,
    fill_gesture_counts: bool,
    suggestion: Suggestion,
    used_end: CellPos,
    scroll_drag: Option<ScrollDrag>,
    filter: Option<Arc<FilterBar>>,
    filter_open: Option<ColIdx>,
    filter_hover: Option<ColIdx>,
    colors: Colors,
    _theme_watch: [Subscription; 3],
    menu_target: MenuTarget,
    painter: PainterMode,
    pointer: Option<Point<Pixels>>,
    painting_drag: Option<PaintDrag>,
}

#[derive(Clone, Copy, Debug)]
struct ScrollDrag {
    axis: Axis,
    grab: f32,
}

#[derive(Clone, Debug, Default)]
pub struct SheetView {
    pub used_end: CellPos,
    pub layout: Arc<Layout>,
    pub frozen_rows: u32,
    pub frozen_cols: u16,
    pub hidden: Hidden,
    pub merges: Vec<Range>,
    pub filter: Option<Arc<FilterBar>>,
    pub zoom: SheetZoom,
}

impl EventEmitter<GridEvent> for Grid {}

impl Focusable for Grid {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Grid {
    pub fn new(label: SharedString, cx: &mut Context<Self>) -> Grid {
        Grid {
            label,
            focus: cx.focus_handle(),
            layout: Arc::default(),
            cells: Rc::new(HashMap::new()),
            center_runs: Rc::new(RunRows::default()),
            top: RowIdx::default(),
            left: ColIdx::default(),
            shown_rows: (0..40).map(RowIdx::clamped).collect(),
            shown_cols: (0..20).map(ColIdx::clamped).collect(),
            bounds: Bounds::default(),
            selection: Selection {
                active: CellPos::default(),
                corner: CellPos::default(),
            },
            extra_ranges: Arc::default(),
            editor: None,
            entry_check: None,
            zoom: 1.0,
            dragging: false,
            marquee: Arc::default(),
            header_drag: None,
            pending: None,
            review_marks: Rc::new(HashSet::new()),
            note_marks: Rc::new(HashSet::new()),
            note_outline: None,
            hovered_note: None,
            tab_start: None,
            frozen_rows: 0,
            frozen_cols: 0,
            hidden: Hidden::default(),
            merges: Rc::new(Vec::new()),
            last_paint: Rc::new(Cell::new(Duration::ZERO)),
            active_formula: SharedString::default(),
            active_note_description: SharedString::default(),
            active_description: SharedString::default(),
            edge_drag: None,
            resize_hover: None,
            size_tip: None,
            fill_target: None,
            fill_hover: false,
            fill_gesture: FillGesture::Plain,
            fill_gesture_counts: false,
            suggestion: Suggestion::default(),
            used_end: CellPos::default(),
            scroll_drag: None,
            filter: None,
            filter_open: None,
            filter_hover: None,
            colors: Colors::from_theme(cx),
            _theme_watch: [
                cx.observe_global::<Theme>(Grid::refresh_colors),
                cx.observe_global::<HighContrast>(Grid::refresh_colors),
                cx.observe_global::<NoteColors>(Grid::refresh_colors),
            ],
            menu_target: MenuTarget::default(),
            painter: PainterMode::Off,
            pointer: None,
            painting_drag: None,
        }
    }

    fn refresh_colors(&mut self, cx: &mut Context<Self>) {
        self.colors = Colors::from_theme(cx);
        cx.notify();
    }

    // Set by the right click before the context menu is built, so the menu can match it.
    pub fn menu_target(&self) -> MenuTarget {
        self.menu_target
    }

    pub fn set_active_formula(&mut self, formula: SharedString) {
        if self.active_formula != formula {
            self.active_formula = formula;
            self.active_description =
                active_description(&self.active_formula, &self.active_note_description);
        }
    }

    pub fn set_active_note_description(
        &mut self,
        description: SharedString,
        cx: &mut Context<Self>,
    ) {
        if self.active_note_description != description {
            self.active_note_description = description;
            self.active_description =
                active_description(&self.active_formula, &self.active_note_description);
            cx.notify();
        }
    }

    pub fn active_description(&self) -> &SharedString {
        &self.active_description
    }

    pub fn last_paint(&self) -> Duration {
        self.last_paint.get()
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    // Every selected area, the one holding the active cell first.
    pub fn selected_areas(&self) -> Vec<Range> {
        std::iter::once(self.selection.range())
            .chain(self.extra_ranges.iter().copied())
            .collect()
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref()
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn hidden(&self) -> Hidden {
        self.hidden
    }

    fn headers(&self) -> Headers {
        let origin = self.scroll_origin();
        let last = self.shown_rows.last().copied().unwrap_or(origin.row);
        Headers::of(self.hidden, last.offset(1))
    }

    fn row_header(&self) -> f32 {
        self.headers().width
    }

    fn header_height(&self) -> f32 {
        self.headers().height
    }

    fn visible_rows(&self) -> u32 {
        u32::try_from(self.shown_rows.len()).map_or(u32::MAX, |n| n.max(1))
    }

    fn visible_cols(&self) -> u16 {
        u16::try_from(self.shown_cols.len()).map_or(u16::MAX, |n| n.max(1))
    }

    fn scroll_origin(&self) -> CellPos {
        CellPos::new(
            self.top.max(self.first_scrolled_row()),
            self.left.max(self.first_scrolled_col()),
        )
    }

    pub fn is_on_screen(&self, pos: CellPos) -> bool {
        shown_contains(&self.shown_rows, &self.shown_cols, pos)
    }

    // Whether the visible-range cache flags `pos` as a number stored as text.
    // Render and menus read this; the engine is never queried per frame.
    pub fn number_as_text_at(&self, pos: CellPos) -> bool {
        self.cells.get(&pos).is_some_and(|cell| cell.number_as_text)
    }

    pub fn cached_ranges(&self) -> Vec<Range> {
        let margin = if self.scroll_drag.is_some() {
            0
        } else {
            self.visible_rows()
        };
        let origin = self.scroll_origin();
        let floor = self.first_scrolled_row();
        let mut rows = self.layout.rows_before(origin.row, margin, floor);
        rows.extend(&self.shown_rows);
        if let Some(last) = self.shown_rows.last() {
            rows.extend(self.layout.rows_after(*last, margin));
        }
        cached_ranges(&rows, &self.shown_cols, self.frozen_rows, self.frozen_cols)
    }

    fn end_scroll_drag(&mut self, cx: &mut Context<Self>) {
        if self.scroll_drag.take().is_some() {
            cx.emit(GridEvent::ViewportChanged);
            cx.notify();
        }
    }

    fn apply_view(&mut self, view: SheetView) {
        self.layout = view.layout;
        Rc::make_mut(&mut self.center_runs).lay_out(&self.layout);
        (self.frozen_rows, self.frozen_cols) = capped_frozen(view.frozen_rows, view.frozen_cols);
        self.hidden = view.hidden;
        self.merges = Rc::new(view.merges);
        self.used_end = view.used_end;
        self.zoom = drawn_zoom(view.zoom);
        if self
            .filter_open
            .is_some_and(|col| !view.filter.as_ref().is_some_and(|bar| bar.has_button(col)))
        {
            self.filter_open = None;
        }
        self.filter_hover = None;
        self.filter = view.filter;
    }

    pub fn reset(&mut self, view: SheetView, cx: &mut Context<Self>) {
        self.apply_view(view);
        self.filter_open = None;
        self.cells = Rc::new(HashMap::new());
        self.center_runs = Rc::new(RunRows::default());
        self.top = self.layout.row_from(RowIdx::default());
        self.left = self.layout.col_from(ColIdx::default());
        self.editor = None;
        self.suggestion.reset();
        self.marquee = Arc::default();
        self.painting_drag = None;
        self.header_drag = None;
        self.edge_drag = None;
        self.hovered_note = None;
        self.note_outline = None;
        self.selection = Selection {
            active: CellPos::default(),
            corner: CellPos::default(),
        };
        self.clear_extra_ranges();
        self.viewport_changed(cx);
        cx.emit(GridEvent::SelectionChanged);
    }

    pub fn view_state(&self) -> ViewState {
        ViewState {
            selection: self.selection,
            top: self.top,
            left: self.left,
        }
    }

    pub fn restore_view(&mut self, state: ViewState, cx: &mut Context<Self>) {
        self.selection = state.selection;
        self.clear_extra_ranges();
        self.top = self.layout.row_from(state.top);
        self.left = self.layout.col_from(state.left);
        self.tab_start = None;
        self.viewport_changed(cx);
        cx.emit(GridEvent::SelectionChanged);
    }

    pub fn update_view(&mut self, view: SheetView, cx: &mut Context<Self>) {
        self.apply_view(view);
        self.viewport_changed(cx);
    }

    pub fn replace_cells(&mut self, cells: HashMap<CellPos, GridCell>, cx: &mut Context<Self>) {
        self.cells = Rc::new(cells);
        cx.notify();
    }

    pub fn merge_cells(
        &mut self,
        fresh: HashMap<CellPos, GridCell>,
        covered: &[Range],
        cx: &mut Context<Self>,
    ) {
        let old = std::mem::take(&mut self.cells);
        self.cells = Rc::new(cell_cache::merge(old, fresh, covered));
        cx.notify();
    }

    pub fn set_center_runs(&mut self, runs: Vec<StartedRun>, cx: &mut Context<Self>) {
        self.center_runs = Rc::new(RunRows::new(runs, &self.layout));
        cx.notify();
    }

    // The rows the grid paints and the column window they are painted in. Run building
    // reads only through this window, never the engine per frame.
    pub fn runs_window(&self) -> RunsWindow {
        let mut rows: Vec<RowIdx> = (0..self.frozen_rows)
            .map(|row| RowIdx::clamped(i64::from(row)))
            .collect();
        rows.extend(&self.shown_rows);
        let (scroll_left, scroll_right) = self
            .shown_cols
            .first()
            .zip(self.shown_cols.last())
            .map_or((ColIdx::default(), ColIdx::default()), |(left, right)| {
                (*left, *right)
            });
        RunsWindow {
            rows,
            frozen_cols: self.frozen_cols,
            scroll_left,
            scroll_right,
        }
    }

    pub fn update_cells(
        &mut self,
        changes: impl IntoIterator<Item = (CellPos, GridCell)>,
        cx: &mut Context<Self>,
    ) {
        let cells = Rc::make_mut(&mut self.cells);
        for (pos, cell) in changes {
            cells.insert(pos, cell);
        }
        cx.notify();
    }

    // Typed text shows at once while a recalculation runs; the recalculation's own
    // refresh of the cache replaces it, so it never outlives the document or sheet.
    pub fn show_typed(&mut self, range: Range, text: &str, cx: &mut Context<Self>) {
        if range.cell_count() > MAX_TYPED_PREVIEW_CELLS {
            return;
        }
        let text: SharedString = text.to_string().into();
        let changes: Vec<_> = range
            .positions()
            .filter_map(|pos| Some((pos, typed_preview(self.cells.get(&pos), &text)?)))
            .collect();
        self.update_cells(changes, cx);
    }

    pub fn marquee(&self) -> &[Range] {
        &self.marquee
    }

    pub fn set_marquee(&mut self, areas: &[Range], cx: &mut Context<Self>) {
        self.marquee = Arc::from(areas);
        cx.notify();
    }

    pub fn set_format_painter(&mut self, mode: PainterMode, cx: &mut Context<Self>) {
        if self.painter != mode {
            self.painter = mode;
            if mode != PainterMode::Off {
                self.cancel_fill(cx);
                self.change_fill(cx, |grid| grid.fill_hover = false);
            } else {
                self.painting_drag = None;
            }
            cx.notify();
        }
    }

    // Cells an agent asked to change and the user has not decided on yet.
    pub fn set_pending(&mut self, range: Option<Range>, cx: &mut Context<Self>) {
        if self.pending != range {
            self.pending = range;
            cx.notify();
        }
    }

    pub fn set_review_marks(&mut self, marks: HashSet<CellPos>, cx: &mut Context<Self>) {
        if *self.review_marks != marks {
            self.review_marks = Rc::new(marks);
            cx.notify();
        }
    }

    pub fn set_note_marks(&mut self, marks: HashSet<CellPos>, cx: &mut Context<Self>) {
        if *self.note_marks != marks {
            self.note_marks = Rc::new(marks);
            if self
                .hovered_note
                .is_some_and(|cell| !self.note_marks.contains(&cell))
            {
                self.hovered_note = None;
            }
            cx.notify();
        }
    }

    pub fn set_note_outline(&mut self, pos: Option<CellPos>, cx: &mut Context<Self>) {
        if self.note_outline != pos {
            self.note_outline = pos;
            cx.notify();
        }
    }

    pub fn is_pointer_busy(&self) -> bool {
        self.pointer_busy() || self.header_drag.is_some() || self.painting_drag.is_some()
    }

    pub fn grid_size(&self) -> (f32, f32) {
        (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        )
    }

    pub fn note_cell_rect(&self, pos: CellPos) -> Option<(f32, f32, f32, f32)> {
        let range = self.merge_at(pos).unwrap_or_else(|| Range::single(pos));
        let z = self.zoom;
        let width = f32::from(self.bounds.size.width);
        let height = f32::from(self.bounds.size.height);
        let mut x = self.row_header() * z;
        let mut left: Option<f32> = None;
        let mut right: Option<f32> = None;
        let frozen_cols = (0..self.frozen_cols).map(|c| ColIdx::clamped(i64::from(c)));
        for col in frozen_cols.chain(self.shown_cols.iter().copied()) {
            if x >= width {
                break;
            }
            let w = self.layout.col_width(col) * z;
            if w > 0.0 && (range.start.col..=range.end.col).contains(&col) {
                left.get_or_insert(x);
                right = Some(x + w);
            }
            x += w;
        }
        let mut y = self.header_height() * z;
        let mut top: Option<f32> = None;
        let mut bottom: Option<f32> = None;
        let frozen_rows = (0..self.frozen_rows).map(|r| RowIdx::clamped(i64::from(r)));
        for row in frozen_rows.chain(self.shown_rows.iter().copied()) {
            if y >= height {
                break;
            }
            let h = self.layout.row_height(row) * z;
            if h > 0.0 && (range.start.row..=range.end.row).contains(&row) {
                top.get_or_insert(y);
                bottom = Some(y + h);
            }
            y += h;
        }
        let (x0, x1, y0, y1) = (left?, right?, top?, bottom?);
        let x0 = x0.max(self.row_header() * z);
        let y0 = y0.max(self.header_height() * z);
        let x1 = x1.min(width);
        let y1 = y1.min(height);
        (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
    }

    // Same rect as `note_cell_rect`, clamped to the viewport edge when `pos` scrolled away
    // so an open note editor stays anchored to the side its cell left through.
    pub fn note_cell_rect_clamped(&self, pos: CellPos) -> Option<(f32, f32, f32, f32)> {
        if let Some(rect) = self.note_cell_rect(pos) {
            return Some(rect);
        }
        let width = f32::from(self.bounds.size.width);
        let height = f32::from(self.bounds.size.height);
        let z = self.zoom;
        let header_x = self.row_header() * z;
        let header_y = self.header_height() * z;
        if width <= header_x || height <= header_y {
            return None;
        }
        let range = self.merge_at(pos).unwrap_or_else(|| Range::single(pos));
        let (frozen_w, frozen_h) = self.frozen_size();
        let pane_x = (header_x + frozen_w * z).min(width);
        let pane_y = (header_y + frozen_h * z).min(height);

        let mut x = header_x;
        let mut left: Option<f32> = None;
        let mut right: Option<f32> = None;
        let frozen_cols = (0..self.frozen_cols).map(|c| ColIdx::clamped(i64::from(c)));
        for col in frozen_cols.chain(self.shown_cols.iter().copied()) {
            if x >= width {
                break;
            }
            let w = self.layout.col_width(col) * z;
            if w > 0.0 && (range.start.col..=range.end.col).contains(&col) {
                left.get_or_insert(x);
                right = Some(x + w);
            }
            x += w;
        }
        let (x0, x1) = match (left, right) {
            (Some(l), Some(r)) => (l.max(header_x), r.min(width)),
            _ => {
                let first_col = self.shown_cols.first().copied().unwrap_or(self.left);
                if range.end.col < first_col {
                    (pane_x, pane_x)
                } else {
                    (width, width)
                }
            }
        };

        let mut y = header_y;
        let mut top: Option<f32> = None;
        let mut bottom: Option<f32> = None;
        let frozen_rows = (0..self.frozen_rows).map(|r| RowIdx::clamped(i64::from(r)));
        for row in frozen_rows.chain(self.shown_rows.iter().copied()) {
            if y >= height {
                break;
            }
            let h = self.layout.row_height(row) * z;
            if h > 0.0 && (range.start.row..=range.end.row).contains(&row) {
                top.get_or_insert(y);
                bottom = Some(y + h);
            }
            y += h;
        }
        let (y0, y1) = match (top, bottom) {
            (Some(t), Some(b)) => (t.max(header_y), b.min(height)),
            _ => {
                let first_row = self.shown_rows.first().copied().unwrap_or(self.top);
                if range.end.row < first_row {
                    (pane_y, pane_y)
                } else {
                    (height, height)
                }
            }
        };
        Some((x0, y0, x1, y1))
    }

    pub fn click_under(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_mouse_down(event, window, cx);
    }

    pub fn right_click_under(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_right_mouse_down(event, window, cx);
    }

    fn note_at_pointer(&self, position: Point<Pixels>) -> Option<CellPos> {
        if self.note_marks.is_empty()
            || self.editor.is_some()
            || self.is_pointer_busy()
            || self.resize_hover.is_some()
            || self.fill_hover
            || self.filter_hover.is_some()
        {
            return None;
        }
        let cell = self.cell_at(position)?;
        if self.layout.row_height(cell.row) <= 0.0 || self.layout.col_width(cell.col) <= 0.0 {
            return None;
        }
        match self.merge_at(cell) {
            Some(merge) => paint::note_in_merge(merge, &self.note_marks),
            None => self.note_marks.contains(&cell).then_some(cell),
        }
    }

    fn update_note_hover(&mut self, next: Option<CellPos>, cx: &mut Context<Self>) {
        if self.hovered_note != next {
            self.hovered_note = next;
            cx.emit(GridEvent::NoteHoverChanged(next));
        }
    }

    fn dismiss_note_hover(&mut self, cx: &mut Context<Self>) {
        self.hovered_note = None;
        cx.emit(GridEvent::NoteHoverDismissed);
    }

    // Bottom-left corner of the active cell relative to the grid, or `None` when it is
    // scrolled out of view.
    pub fn active_cell_corner(&self) -> Option<Point<Pixels>> {
        self.cell_corner(self.selection.active)
    }

    // Bottom-left corner of `pos` relative to the grid, or `None` when it is scrolled
    // out of view.
    pub fn cell_corner(&self, pos: CellPos) -> Option<Point<Pixels>> {
        let (frozen_w, frozen_h) = self.frozen_size();
        let x = if pos.col.get() < self.frozen_cols {
            (0..=pos.col.get())
                .map(|c| self.layout.col_width(ColIdx::clamped(i64::from(c))))
                .sum()
        } else {
            let at = self.shown_cols.binary_search(&pos.col).ok()?;
            frozen_w
                + self.shown_cols[..=at]
                    .iter()
                    .map(|col| self.layout.col_width(*col))
                    .sum::<f32>()
        };
        let y = if pos.row.get() < self.frozen_rows {
            (0..=pos.row.get())
                .map(|r| self.layout.row_height(RowIdx::clamped(i64::from(r))))
                .sum()
        } else {
            let at = self.shown_rows.binary_search(&pos.row).ok()?;
            frozen_h
                + self.shown_rows[..=at]
                    .iter()
                    .map(|row| self.layout.row_height(*row))
                    .sum::<f32>()
        };
        let left = (self.row_header() + x) * self.zoom;
        let top = (self.header_height() + y) * self.zoom;
        let inside =
            left <= f32::from(self.bounds.size.width) && top <= f32::from(self.bounds.size.height);
        inside.then(|| point(px(left), px(top)))
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = drawn_zoom(SheetZoom::from_factor(zoom));
        if zoom == self.zoom {
            return;
        }
        self.zoom = zoom;
        self.viewport_changed(cx);
        cx.emit(GridEvent::ZoomChanged);
    }

    pub fn show_range(&mut self, range: Range, cx: &mut Context<Self>) {
        self.tab_start = None;
        self.selection = Selection {
            active: range.start,
            corner: range.end,
        };
        self.clear_extra_ranges();
        self.scroll_into_view(range.start, cx);
        cx.emit(GridEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_ranges(&mut self, ranges: &[Range], cx: &mut Context<Self>) {
        let Some((first, rest)) = ranges.split_first() else {
            return;
        };
        let selection = Selection {
            active: first.start,
            corner: first.end,
        };
        self.select_ranges_from(selection, rest, cx);
    }

    // The area of `selection` first, with its active cell where it is, then `rest`.
    pub fn select_ranges_from(
        &mut self,
        selection: Selection,
        rest: &[Range],
        cx: &mut Context<Self>,
    ) {
        self.tab_start = None;
        self.selection = selection;
        self.extra_ranges = Arc::from(rest);
        let (row, col) = reveal_axes(selection.active, selection.corner);
        self.reveal(
            row.map(|_| selection.active.row),
            col.map(|_| selection.active.col),
            cx,
        );
        cx.emit(GridEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select(&mut self, active: CellPos, corner: CellPos, cx: &mut Context<Self>) {
        self.tab_start = None;
        self.selection = Selection { active, corner };
        self.clear_extra_ranges();
        let (row, col) = reveal_axes(active, corner);
        self.reveal(row, col, cx);
        cx.emit(GridEvent::SelectionChanged);
        cx.notify();
    }

    fn areas(&self) -> Areas {
        Areas {
            selection: self.selection,
            extras: Arc::clone(&self.extra_ranges),
        }
    }

    fn place_areas(&mut self, areas: Areas, cx: &mut Context<Self>) {
        self.tab_start = None;
        let Areas { selection, extras } = areas;
        self.selection = selection;
        self.extra_ranges = extras;
        let (row, col) = reveal_axes(selection.active, selection.corner);
        self.reveal(row, col, cx);
        cx.emit(GridEvent::SelectionChanged);
        cx.notify();
    }

    // Moves the selection without scrolling to it, for a result the user did not ask to see.
    pub fn select_in_place(&mut self, active: CellPos, corner: CellPos, cx: &mut Context<Self>) {
        self.tab_start = None;
        self.selection = Selection { active, corner };
        self.clear_extra_ranges();
        cx.emit(GridEvent::SelectionChanged);
        cx.notify();
    }

    // The extra areas only live as long as the selection that came with them.
    fn clear_extra_ranges(&mut self) {
        if !self.extra_ranges.is_empty() {
            self.extra_ranges = Arc::default();
        }
    }

    pub fn begin_edit(
        &mut self,
        pos: CellPos,
        text: String,
        caret: usize,
        mode: EditMode,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_note_hover(cx);
        self.suggestion.reset();
        let (text, caret, stored) = if text.contains("\r\n") {
            let before_caret = text[..caret].replace("\r\n", "\n").len();
            (text.replace("\r\n", "\n"), before_caret, Some(text))
        } else {
            (text, caret, None)
        };
        self.editor = Some(Editor {
            pos,
            text,
            caret,
            mode,
            point: None,
            stored,
            left_as: None,
            opened_as: None,
        });
        // A press on the grid can be what brought the editor back, and it is no selection.
        self.dragging = false;
        cx.emit(GridEvent::EditChanged);
        cx.notify();
    }

    // For a cell that shows what a formula elsewhere fills in: entering its value as it is would
    // write over the fill.
    pub fn enter_only_if_changed(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.left_as = Some(editor.text.clone());
        }
    }

    pub fn opened_on_the_cell_text(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.opened_as = Some(editor.text.clone());
        }
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        if self.editor.take().is_some() {
            self.suggestion.reset();
            cx.emit(GridEvent::EditChanged);
            cx.notify();
        }
    }

    // For an edit another command ends: a cell only opened is no edit then. Typing the same text
    // over a cell is one, as it can turn a number stored as text into a number.
    pub fn take_edit(&mut self, cx: &mut Context<Self>) -> Option<(CellPos, String)> {
        let editor = self.editor.take()?;
        self.suggestion.reset();
        cx.emit(GridEvent::EditChanged);
        let untouched = editor.is_unchanged() || editor.opened_as.as_ref() == Some(&editor.text);
        (!untouched).then_some((editor.pos, editor.into_text()))
    }

    pub fn set_entry_check(&mut self, check: EntryCheck) {
        self.entry_check = Some(check);
    }

    // False when the entry is refused: the editor stays open, and whatever ended the edit must
    // do nothing.
    #[must_use]
    fn commit_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.editor.take() else {
            return true;
        };
        self.suggestion.reset();
        if !editor.is_unchanged() {
            let Some(Entry { pos, text, .. }) = self.accepted(editor, None, cx) else {
                return false;
            };
            cx.emit(GridEvent::Commit { pos, text });
        }
        cx.emit(GridEvent::EditChanged);
        true
    }

    fn commit_to_selection(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        self.suggestion.reset();
        let ranges = self.selected_areas();
        if !editor.is_unchanged() || ranges != [Range::single(editor.pos)] {
            let Some(Entry { pos, text, .. }) = self.accepted(editor, Some(ranges.clone()), cx)
            else {
                return;
            };
            cx.emit(GridEvent::CommitToSelection { pos, text, ranges });
        }
        self.tab_start = None;
        cx.emit(GridEvent::EditChanged);
        cx.notify();
    }

    // What the editor enters. Refused, the editor goes back with its text, where the arrows now
    // move the cursor.
    fn accepted(
        &mut self,
        editor: Editor,
        filled: Option<Vec<Range>>,
        cx: &mut Context<Self>,
    ) -> Option<Entry> {
        let entry = Entry {
            pos: editor.pos,
            text: editor.clone().into_text(),
            filled,
        };
        let accepts = self
            .entry_check
            .clone()
            .is_none_or(|check| check(&entry, cx));
        if accepts {
            return Some(entry);
        }
        self.editor = Some(Editor {
            mode: EditMode::Edit,
            point: None,
            ..editor
        });
        cx.emit(GridEvent::EntryRefused(entry));
        cx.emit(GridEvent::EditChanged);
        cx.notify();
        None
    }

    fn move_active(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let pos = self.step_visible(self.selection.active, direction);
        self.select(pos, pos, cx);
    }

    // Arrow keys pass over hidden rows and columns, as in Excel; at the sheet edge, or
    // when everything beyond is hidden, the position stays put.
    fn step_visible(&self, from: CellPos, direction: Direction) -> CellPos {
        let mut pos = from;
        loop {
            let next = step(pos, direction, 1);
            if next == pos {
                return from;
            }
            pos = next;
            let hidden = match direction {
                Direction::Up | Direction::Down => self.layout.row_height(pos.row) == 0.0,
                Direction::Left | Direction::Right => self.layout.col_width(pos.col) == 0.0,
            };
            if !hidden {
                return pos;
            }
        }
    }

    fn navigate(&mut self, direction: Direction, extend: bool, cx: &mut Context<Self>) {
        let shown = self.suggestions().len();
        if shown > 0 && !extend && matches!(direction, Direction::Up | Direction::Down) {
            let highlighted = self.suggestion.highlighted.min(shown - 1);
            self.suggestion.highlighted = match direction {
                Direction::Up => (highlighted + shown - 1) % shown,
                _ => (highlighted + 1) % shown,
            };
            cx.notify();
            return;
        }
        if let Some(editor) = &mut self.editor {
            if editor.can_point() {
                let (anchor, corner) = match editor.point {
                    Some(point) if extend => (point.anchor, step(point.corner, direction, 1)),
                    Some(point) => {
                        let moved = step(point.corner, direction, 1);
                        (moved, moved)
                    }
                    None => {
                        let first = step(editor.pos, direction, 1);
                        (first, first)
                    }
                };
                editor.insert_reference(anchor, corner);
                self.scroll_into_view(corner, cx);
                cx.emit(GridEvent::EditChanged);
                cx.notify();
                return;
            }
            if editor.mode == EditMode::Edit {
                match direction {
                    Direction::Left => editor.caret = prev_boundary(&editor.text, editor.caret),
                    Direction::Right => editor.caret = next_boundary(&editor.text, editor.caret),
                    Direction::Up | Direction::Down => {
                        editor.caret =
                            editor_lines::move_vertically(&editor.text, editor.caret, direction);
                    }
                }
                cx.notify();
                return;
            }
            if !self.commit_edit(cx) {
                return;
            }
        }
        if extend {
            let corner = self.step_visible(self.selection.corner, direction);
            self.select(self.selection.active, corner, cx);
        } else {
            self.move_active(direction, cx);
        }
    }

    fn page(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        let lines = i64::from(self.visible_rows().saturating_sub(1).max(1));
        let delta = if down { lines } else { -lines };
        self.top = self.shifted_row(self.top, delta);
        let moving = if extend {
            self.selection.corner
        } else {
            self.selection.active
        };
        let landed = self.shifted_row(moving.row, delta);
        let selection = moved_selection(self.selection, extend, CellPos::new(landed, moving.col));
        self.select(selection.active, selection.corner, cx);
        self.viewport_changed(cx);
    }

    fn fully_shown_rows(&self) -> &[RowIdx] {
        &self.shown_rows[..self.shown_rows.len().saturating_sub(1)]
    }

    fn fully_shown_cols(&self) -> &[ColIdx] {
        &self.shown_cols[..self.shown_cols.len().saturating_sub(1)]
    }

    fn shifted_row(&self, from: RowIdx, delta: i64) -> RowIdx {
        let lines = u32::try_from(delta.unsigned_abs()).unwrap_or(u32::MAX);
        let landed = if delta >= 0 {
            self.layout.rows_after(from, lines).last().copied()
        } else {
            self.layout
                .rows_before(from, lines, RowIdx::default())
                .first()
                .copied()
        };
        landed.unwrap_or(from)
    }

    fn shifted_col(&self, from: ColIdx, delta: i64) -> ColIdx {
        let lines = u32::try_from(delta.unsigned_abs()).unwrap_or(u32::MAX);
        let landed = if delta >= 0 {
            self.layout.cols_after(from, lines).last().copied()
        } else {
            self.layout
                .cols_before(from, lines, ColIdx::default())
                .first()
                .copied()
        };
        landed.unwrap_or(from)
    }

    // Frozen rows and columns are always on screen, so only the scrolled pane moves.
    // The new origin is found by the sizes of the lines up to the target, not by how many
    // lines are shown now: wide or tall lines near the target fit fewer than the current ones.
    fn scroll_into_view(&mut self, pos: CellPos, cx: &mut Context<Self>) {
        self.reveal(Some(pos.row), Some(pos.col), cx);
    }

    fn reveal(&mut self, row: Option<RowIdx>, col: Option<ColIdx>, cx: &mut Context<Self>) {
        // Second pass: the row header width can change once the first scroll lands.
        for _ in 0..2 {
            let (width, height) = self.viewport_extent();
            let origin = self.scroll_origin();
            let mut top = origin.row;
            let mut left = origin.col;
            if let Some(row) = row
                && row.get() >= self.frozen_rows
            {
                if row < top {
                    top = row;
                } else if self
                    .fully_shown_rows()
                    .last()
                    .is_none_or(|last| row > *last)
                {
                    let floor = self.first_scrolled_row();
                    top = self.layout.row_ending_at(row, height, floor);
                }
            }
            if let Some(col) = col
                && col.get() >= self.frozen_cols
            {
                if col < left {
                    left = col;
                } else if self
                    .fully_shown_cols()
                    .last()
                    .is_none_or(|last| col > *last)
                {
                    let floor = self.first_scrolled_col();
                    left = self.layout.col_ending_at(col, width, floor);
                }
            }
            if (top, left) == (self.top, self.left) {
                return;
            }
            self.top = top;
            self.left = left;
            self.viewport_changed(cx);
        }
    }

    fn viewport_changed(&mut self, cx: &mut Context<Self>) {
        self.recompute_viewport(cx);
        cx.emit(GridEvent::ViewportChanged);
        cx.notify();
    }

    fn viewport_extent(&self) -> (f32, f32) {
        pane_extent(
            (
                f32::from(self.bounds.size.width),
                f32::from(self.bounds.size.height),
            ),
            self.zoom,
            self.headers(),
            self.frozen_size(),
        )
    }

    fn recompute_viewport(&mut self, _cx: &mut Context<Self>) {
        let (width, height) = self.viewport_extent();
        let origin = self.scroll_origin();
        self.shown_cols = self.layout.shown_cols(origin.col, width);
        self.shown_rows = self.layout.shown_rows(origin.row, height);
    }

    // Positions on a scrollbar count shown lines past the frozen panes, so a filter that
    // leaves few rows gives a bar over those rows and not over the row numbers.
    fn scroll_of(&self, axis: Axis) -> Scroll {
        let origin = self.scroll_origin();
        let layout = &self.layout;
        match axis {
            Axis::Vertical => {
                let frozen = layout.row_ordinal(self.first_scrolled_row());
                Scroll {
                    first: layout.row_ordinal(origin.row).saturating_sub(frozen),
                    visible: self.visible_rows(),
                    used: layout
                        .shown_rows_through(self.used_end.row)
                        .saturating_sub(frozen),
                }
            }
            Axis::Horizontal => {
                let frozen = layout.col_ordinal(self.first_scrolled_col());
                Scroll {
                    first: layout.col_ordinal(origin.col).saturating_sub(frozen),
                    visible: u32::from(self.visible_cols()),
                    used: layout
                        .shown_cols_through(self.used_end.col)
                        .saturating_sub(frozen),
                }
            }
        }
    }

    fn first_scrolled_row(&self) -> RowIdx {
        RowIdx::clamped(i64::from(self.frozen_rows))
    }

    fn first_scrolled_col(&self) -> ColIdx {
        ColIdx::clamped(i64::from(self.frozen_cols))
    }

    fn track_of(&self, axis: Axis) -> Track {
        match axis {
            Axis::Vertical => Track::along(
                f32::from(self.bounds.size.height),
                self.header_height() * self.zoom,
            ),
            Axis::Horizontal => Track::along(
                f32::from(self.bounds.size.width),
                self.row_header() * self.zoom,
            ),
        }
    }

    fn bar_of(&self, axis: Axis) -> Bar {
        Bar {
            scroll: self.scroll_of(axis),
            track: self.track_of(axis),
            dragging: self.scroll_drag.is_some_and(|drag| drag.axis == axis),
        }
    }

    fn scroll_to(&mut self, axis: Axis, first: u32, cx: &mut Context<Self>) {
        match axis {
            Axis::Vertical => {
                let frozen = self.layout.row_ordinal(self.first_scrolled_row());
                if let Some(top) = self.layout.row_at_ordinal(frozen.saturating_add(first)) {
                    self.top = top;
                }
            }
            Axis::Horizontal => {
                let frozen = self.layout.col_ordinal(self.first_scrolled_col());
                if let Some(left) = self.layout.col_at_ordinal(frozen.saturating_add(first)) {
                    self.left = left;
                }
            }
        }
        self.viewport_changed(cx);
    }

    // The scrollbars sit inside the grid, so a press there never reaches the cells.
    fn on_scrollbar_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let local = (
            f32::from(position.x - self.bounds.origin.x),
            f32::from(position.y - self.bounds.origin.y),
        );
        let size = (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        );
        for axis in [Axis::Vertical, Axis::Horizontal] {
            let scroll = self.scroll_of(axis);
            match scrollbar::hit(axis, local, size, self.track_of(axis), scroll) {
                Some(BarHit::Thumb { axis, grab }) => {
                    self.scroll_drag = Some(ScrollDrag { axis, grab });
                    cx.notify();
                    return true;
                }
                Some(BarHit::Track { axis, page }) => {
                    self.scroll_to(axis, scroll.paged(page), cx);
                    return true;
                }
                None => {}
            }
        }
        false
    }

    fn drag_scrollbar(
        &mut self,
        drag: ScrollDrag,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let track = self.track_of(drag.axis);
        let along = match drag.axis {
            Axis::Vertical => position.y - self.bounds.origin.y,
            Axis::Horizontal => position.x - self.bounds.origin.x,
        };
        let thumb_start = f32::from(along) - track.start - drag.grab;
        let first = self
            .scroll_of(drag.axis)
            .first_at(thumb_start, track.length);
        if first != self.scroll_of(drag.axis).first {
            self.scroll_to(drag.axis, first, cx);
        }
    }

    fn frozen_size(&self) -> (f32, f32) {
        let width = (0..self.frozen_cols)
            .map(|c| self.layout.col_width(ColIdx::clamped(i64::from(c))))
            .sum();
        let height = (0..self.frozen_rows)
            .map(|r| self.layout.row_height(RowIdx::clamped(i64::from(r))))
            .sum();
        (width, height)
    }

    fn set_bounds(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.viewport_changed(cx);
        }
    }

    // The column edge under the pointer in the column header, or the row edge under it in
    // the row header, with the pointer coordinate along the axis that resizes.
    fn edge_at(&self, position: Point<Pixels>) -> Option<(Edge, f32)> {
        let x = f32::from(position.x - self.bounds.origin.x) / self.zoom;
        let y = f32::from(position.y - self.bounds.origin.y) / self.zoom;
        let headers = self.headers();
        if (0.0..headers.height).contains(&y) {
            let frozen = (0..self.frozen_cols).map(|c| ColIdx::clamped(i64::from(c)));
            let mut edge = headers.width;
            for col in frozen.chain(self.shown_cols.iter().copied()) {
                edge += self.layout.col_width(col);
                if (x - edge).abs() <= RESIZE_GRIP {
                    return Some((Edge::Column(col), x));
                }
                if edge > x + RESIZE_GRIP {
                    return None;
                }
            }
        } else if (0.0..headers.width).contains(&x) {
            let frozen = (0..self.frozen_rows).map(|r| RowIdx::clamped(i64::from(r)));
            let mut edge = headers.height;
            for row in frozen.chain(self.shown_rows.iter().copied()) {
                edge += self.layout.row_height(row);
                if (y - edge).abs() <= RESIZE_GRIP {
                    return Some((Edge::Row(row), y));
                }
                if edge > y + RESIZE_GRIP {
                    return None;
                }
            }
        }
        None
    }

    // Right edge of a visible column and bottom edge of a visible row, in unzoomed grid
    // coordinates.
    fn col_right(&self, target: ColIdx) -> Option<f32> {
        let frozen = (0..self.frozen_cols).map(|c| ColIdx::clamped(i64::from(c)));
        let mut edge = self.row_header();
        for col in frozen.chain(self.shown_cols.iter().copied()) {
            edge += self.layout.col_width(col);
            if col == target {
                return Some(edge);
            }
        }
        None
    }

    fn row_bottom(&self, target: RowIdx) -> Option<f32> {
        let frozen = (0..self.frozen_rows).map(|r| RowIdx::clamped(i64::from(r)));
        let mut edge = self.header_height();
        for row in frozen.chain(self.shown_rows.iter().copied()) {
            edge += self.layout.row_height(row);
            if row == target {
                return Some(edge);
            }
        }
        None
    }

    pub fn fill_feedback(&self) -> Option<FillFeedback> {
        match self.fill_target {
            Some(target) => Some(FillFeedback::Dragging {
                source: self.selection.range(),
                target,
                gesture: self.fill_gesture,
            }),
            None => self.fill_hover.then_some(FillFeedback::Hover),
        }
    }

    // Whether the modifier changes what the drag in progress does; it then shows the plus cursor.
    pub fn set_fill_gesture_counts(&mut self, counts: bool, cx: &mut Context<Self>) {
        if self.fill_gesture_counts != counts {
            self.fill_gesture_counts = counts;
            cx.notify();
        }
    }

    fn change_fill(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        let before = self.fill_feedback();
        change(self);
        if self.fill_feedback() != before {
            cx.emit(GridEvent::FillFeedbackChanged);
            cx.notify();
        }
    }

    fn cancel_fill(&mut self, cx: &mut Context<Self>) {
        self.change_fill(cx, |grid| {
            grid.fill_target = None;
            grid.fill_gesture = FillGesture::Plain;
        });
    }

    // The fill handle: the small square at the bottom-right corner of the selection.
    fn on_fill_handle(&self, position: Point<Pixels>) -> bool {
        if self.editor.is_some()
            || self.painter != PainterMode::Off
            || !self.extra_ranges.is_empty()
        {
            return false;
        }
        let end = self.selection.range().end;
        let (Some(right), Some(bottom)) = (self.col_right(end.col), self.row_bottom(end.row))
        else {
            return false;
        };
        let pointer = (
            f32::from(position.x - self.bounds.origin.x),
            f32::from(position.y - self.bounds.origin.y),
        );
        fill_handle::on_handle(pointer, (right * self.zoom, bottom * self.zoom), self.zoom)
    }

    // The release position decides the target, so a drag that moved once or not at all
    // between press and release still fills where it ended.
    fn finish_fill_drag(
        &mut self,
        position: Point<Pixels>,
        gesture: FillGesture,
        cx: &mut Context<Self>,
    ) {
        let Some(last) = self.fill_target else {
            return;
        };
        let source = self.selection.range();
        let target = match self.hit(position) {
            Hit::Cell(pos) => fill_handle::target_for(source, pos),
            _ => last,
        };
        self.cancel_fill(cx);
        if target != source {
            cx.emit(GridEvent::FillRequested {
                source,
                target,
                gesture,
            });
            self.select(target.start, target.end, cx);
        }
        cx.notify();
    }

    // The cell a click at this window position would select; None on headers and scrollbars.
    pub fn cell_at(&self, position: Point<Pixels>) -> Option<CellPos> {
        if !self.bounds.contains(&position) || self.over_scrollbar(position) {
            return None;
        }
        cell_of(&self.hit(position))
    }

    fn over_scrollbar(&self, position: Point<Pixels>) -> bool {
        let local = (
            f32::from(position.x - self.bounds.origin.x),
            f32::from(position.y - self.bounds.origin.y),
        );
        let size = (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        );
        [Axis::Vertical, Axis::Horizontal].into_iter().any(|axis| {
            scrollbar::hit(axis, local, size, self.track_of(axis), self.scroll_of(axis)).is_some()
        })
    }

    fn hit(&self, position: Point<Pixels>) -> Hit {
        let x = f32::from(position.x - self.bounds.origin.x) / self.zoom;
        let y = f32::from(position.y - self.bounds.origin.y) / self.zoom;
        let (frozen_w, frozen_h) = self.frozen_size();
        let origin = self.scroll_origin();
        let headers = self.headers();
        let body_y = y - headers.height;
        let body_x = x - headers.width;
        let row = if body_y < frozen_h {
            self.layout.row_at(RowIdx::default(), body_y)
        } else {
            self.layout.row_at(origin.row, body_y - frozen_h)
        };
        let col = if body_x < frozen_w {
            self.layout.col_at(ColIdx::default(), body_x)
        } else {
            self.layout.col_at(origin.col, body_x - frozen_w)
        };
        match region_at(x, y, headers) {
            Region::Corner => Hit::Corner,
            Region::RowHeader => Hit::RowHeader(row),
            Region::ColHeader => Hit::ColHeader(col),
            Region::Body => Hit::Cell(CellPos::new(row, col)),
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_note_hover(cx);
        window.focus(&self.focus, cx);
        if self.on_scrollbar_down(event.position, cx) {
            return;
        }
        if let Some((edge, start)) = self.edge_at(event.position) {
            if event.click_count >= 2 {
                cx.emit(GridEvent::AutoFitRequested {
                    axis: edge.axis(),
                    areas: self.resized_areas(edge),
                });
            } else {
                self.pointer = Some(event.position);
                self.edge_drag = Some(EdgeDrag {
                    edge,
                    start,
                    start_size: self.edge_size(edge),
                });
                cx.notify();
            }
            return;
        }
        if self.on_fill_handle(event.position) {
            let source = self.selection.range();
            let gesture = FillGesture::of(&event.modifiers);
            if event.click_count >= 2 {
                cx.emit(GridEvent::FillDownRequested { source, gesture });
                return;
            }
            self.change_fill(cx, |grid| {
                grid.fill_target = Some(source);
                grid.fill_gesture = gesture;
            });
            return;
        }
        let hit = self.hit(event.position);
        if let (Some(editor), Hit::Cell(pos)) = (&mut self.editor, hit)
            && editor.can_point()
        {
            let anchor = match editor.point {
                Some(point) if event.modifiers.shift => point.anchor,
                _ => pos,
            };
            editor.insert_reference(anchor, pos);
            self.dragging = true;
            cx.emit(GridEvent::EditChanged);
            cx.notify();
            return;
        }
        if !self.commit_edit(cx) {
            return;
        }
        let extend = event.modifiers.shift;
        let painting = self.painter != PainterMode::Off;
        match self.hit(event.position) {
            Hit::Corner => {
                self.select_all(cx);
                if painting {
                    self.painting_drag = Some(PaintDrag::All);
                }
            }
            Hit::RowHeader(row) if painting => {
                let from = if extend {
                    self.selection.active.row
                } else {
                    row
                };
                self.select(
                    CellPos::new(from, ColIdx::default()),
                    CellPos::new(row, ColIdx::LAST),
                    cx,
                );
                self.dragging = !extend;
                self.painting_drag = Some(PaintDrag::Rows(row));
            }
            Hit::ColHeader(col) if painting => {
                let from = if extend {
                    self.selection.active.col
                } else {
                    col
                };
                self.select(
                    CellPos::new(RowIdx::default(), from),
                    CellPos::new(RowIdx::LAST, col),
                    cx,
                );
                self.dragging = !extend;
                self.painting_drag = Some(PaintDrag::Cols(col));
            }
            Hit::RowHeader(row) => self.press_header(Line::Row(row), &event.modifiers, cx),
            Hit::ColHeader(col) => self.press_header(Line::Column(col), &event.modifiers, cx),
            Hit::Cell(pos) if extend => {
                self.select(self.selection.active, pos, cx);
                if painting {
                    self.painting_drag = Some(PaintDrag::Cells);
                }
            }
            Hit::Cell(pos) => {
                self.select(pos, pos, cx);
                self.dragging = true;
                if painting {
                    self.painting_drag = Some(PaintDrag::Cells);
                } else if event.click_count >= 2 {
                    cx.emit(GridEvent::EditRequested(pos));
                }
            }
        }
    }

    // Like Excel, a right click outside the selection first selects what is under the
    // pointer, so the context menu acts on it; inside the selection it keeps it.
    fn on_right_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_note_hover(cx);
        window.focus(&self.focus, cx);
        if !self.commit_edit(cx) {
            return;
        }
        let hit = self.hit(event.position);
        self.menu_target = menu_target_of(&hit);
        if let Some((active, corner)) =
            right_click_selection(&hit, self.selection.range(), &self.extra_ranges)
        {
            self.select(active, corner, cx);
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let pointer_moved = self.pointer != Some(event.position);
        self.pointer = Some(event.position);
        if self.painter != PainterMode::Off && pointer_moved {
            cx.notify();
        }
        if let Some(drag) = self.scroll_drag {
            self.update_note_hover(None, cx);
            if event.pressed_button == Some(MouseButton::Left) {
                self.drag_scrollbar(drag, event.position, cx);
            } else {
                self.end_scroll_drag(cx);
            }
            return;
        }
        if let Some(drag) = self.edge_drag {
            self.update_note_hover(None, cx);
            // Released outside the grid: end the drag where it is.
            if event.pressed_button != Some(MouseButton::Left) {
                self.finish_edge_drag(cx);
                return;
            }
            let now = match drag.edge {
                Edge::Column(_) => f32::from(event.position.x - self.bounds.origin.x),
                Edge::Row(_) => f32::from(event.position.y - self.bounds.origin.y),
            } / self.zoom;
            self.drag_edge_to(drag, now, cx);
            return;
        }
        if self.fill_target.is_some() {
            self.update_note_hover(None, cx);
            let gesture = FillGesture::of(&event.modifiers);
            if event.pressed_button != Some(MouseButton::Left) {
                self.finish_fill_drag(event.position, gesture, cx);
                return;
            }
            let target = match self.hit(event.position) {
                Hit::Cell(pos) => Some(fill_handle::target_for(self.selection.range(), pos)),
                _ => None,
            };
            self.change_fill(cx, |grid| {
                grid.fill_target = target.or(grid.fill_target);
                grid.fill_gesture = gesture;
            });
            return;
        }
        if let Some(anchor) = self.header_drag {
            self.update_note_hover(None, cx);
            if event.pressed_button == Some(MouseButton::Left) {
                self.drag_header(anchor, event.position, cx);
            } else {
                self.header_drag = None;
            }
            return;
        }
        let fill_hover = self.on_fill_handle(event.position);
        if fill_hover != self.fill_hover {
            self.change_fill(cx, |grid| grid.fill_hover = fill_hover);
        }
        let hover = self.edge_at(event.position).map(|(edge, _)| edge);
        if hover != self.resize_hover {
            self.resize_hover = hover;
            cx.notify();
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            self.painting_drag = None;
            let note = if event.pressed_button.is_none() {
                self.note_at_pointer(event.position)
            } else {
                None
            };
            self.update_note_hover(note, cx);
            return;
        }
        self.update_note_hover(None, cx);
        if !self.dragging {
            return;
        }
        let hit = self.hit(event.position);
        if let (Some(editor), Hit::Cell(pos)) = (&mut self.editor, hit)
            && let Some(point) = editor.point
        {
            if point.corner != pos {
                editor.insert_reference(point.anchor, pos);
                cx.emit(GridEvent::EditChanged);
                cx.notify();
            }
            return;
        }
        match self.painting_drag {
            Some(PaintDrag::Rows(anchor_row)) => {
                let row = match self.hit(event.position) {
                    Hit::RowHeader(row) => Some(row),
                    Hit::Cell(pos) => Some(pos.row),
                    _ => None,
                };
                if let Some(row) = row {
                    let active = CellPos::new(anchor_row, ColIdx::default());
                    let corner = CellPos::new(row, ColIdx::LAST);
                    if self.selection.active != active || self.selection.corner != corner {
                        self.selection = Selection { active, corner };
                        self.clear_extra_ranges();
                        cx.emit(GridEvent::SelectionChanged);
                        cx.notify();
                    }
                }
            }
            Some(PaintDrag::Cols(anchor_col)) => {
                let col = match self.hit(event.position) {
                    Hit::ColHeader(col) => Some(col),
                    Hit::Cell(pos) => Some(pos.col),
                    _ => None,
                };
                if let Some(col) = col {
                    let active = CellPos::new(RowIdx::default(), anchor_col);
                    let corner = CellPos::new(RowIdx::LAST, col);
                    if self.selection.active != active || self.selection.corner != corner {
                        self.selection = Selection { active, corner };
                        self.clear_extra_ranges();
                        cx.emit(GridEvent::SelectionChanged);
                        cx.notify();
                    }
                }
            }
            _ => {
                if let Hit::Cell(pos) = self.hit(event.position)
                    && pos != self.selection.corner
                {
                    self.selection.corner = pos;
                    self.clear_extra_ranges();
                    cx.emit(GridEvent::SelectionChanged);
                    cx.notify();
                }
            }
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dragging = false;
        self.header_drag = None;
        self.end_scroll_drag(cx);
        self.finish_edge_drag(cx);
        self.finish_fill_drag(event.position, FillGesture::of(&event.modifiers), cx);
        if self.painting_drag.take().is_some() && self.painter != PainterMode::Off {
            cx.emit(GridEvent::FormatPainterPaint(self.selection.range()));
        }
    }

    fn on_scroll(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_note_hover(cx);
        let line = px(20.0 * self.zoom);
        let delta = event.delta.pixel_delta(line);
        if event.modifiers.control {
            let step = if f32::from(delta.y) > 0.0 { 0.1 } else { -0.1 };
            self.set_zoom(self.zoom + step, cx);
            return;
        }
        let rows = -(f32::from(delta.y) / f32::from(line) * 3.0).round() as i64;
        let cols = -(f32::from(delta.x) / f32::from(line)).round() as i64;
        let (rows, cols) = if event.modifiers.shift {
            (0, rows)
        } else {
            (rows, cols)
        };
        if rows != 0 || cols != 0 {
            self.top = self.shifted_row(self.top, rows);
            self.left = self.shifted_col(self.left, cols);
            self.viewport_changed(cx);
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let m = keystroke.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return;
        }
        let Some(typed) = keystroke.key_char.as_ref() else {
            return;
        };
        if typed.chars().any(char::is_control) {
            return;
        }
        self.dismiss_note_hover(cx);
        match &mut self.editor {
            Some(editor) => {
                editor.insert(typed);
                self.suggestion.reset();
            }
            None => {
                let pos = self.selection.active;
                self.editor = Some(Editor {
                    pos,
                    text: typed.clone(),
                    caret: typed.len(),
                    mode: EditMode::Enter,
                    point: None,
                    stored: None,
                    left_as: None,
                    opened_as: None,
                });
            }
        }
        cx.emit(GridEvent::EditChanged);
        cx.stop_propagation();
        cx.notify();
    }

    // Only while the edited cell is on screen, so keys never act on a list nobody sees.
    fn suggestions(&self) -> Vec<&'static str> {
        let Some(editor) = &self.editor else {
            return Vec::new();
        };
        if self.col_right(editor.pos.col).is_none() || self.row_bottom(editor.pos.row).is_none() {
            return Vec::new();
        }
        autocomplete::token_at(&editor.text, editor.caret)
            .map(|(_, prefix)| autocomplete::suggestions(prefix))
            .unwrap_or_default()
    }

    // Tab with the list open inserts the highlighted function and its "(", as in Excel.
    fn accept_suggestion(&mut self, cx: &mut Context<Self>) -> bool {
        let suggestions = self.suggestions();
        let index = self
            .suggestion
            .highlighted
            .min(suggestions.len().saturating_sub(1));
        let Some(name) = suggestions.get(index).copied() else {
            return false;
        };
        let Some(editor) = &mut self.editor else {
            return false;
        };
        let Some((start, _)) = autocomplete::token_at(&editor.text, editor.caret) else {
            return false;
        };
        let inserted = format!("{name}(");
        editor.text.replace_range(start..editor.caret, &inserted);
        editor.caret = start + inserted.len();
        editor.point = None;
        self.suggestion.reset();
        cx.emit(GridEvent::EditChanged);
        cx.notify();
        true
    }

    // A drag in progress keeps receiving moves while it crosses the popover.
    fn pointer_busy(&self) -> bool {
        self.dragging
            || self.edge_drag.is_some()
            || self.fill_target.is_some()
            || self.scroll_drag.is_some()
    }

    fn render_suggestions(&self, window: &Window, cx: &App) -> Option<impl IntoElement> {
        let suggestions = self.suggestions();
        let editor = self.editor.as_ref()?;
        if suggestions.is_empty() {
            return None;
        }
        let right = self.col_right(editor.pos.col)?;
        let bottom = self.row_bottom(editor.pos.row)?;
        let left = right - self.layout.col_width(editor.pos.col);
        let top = bottom - self.layout.row_height(editor.pos.row);
        let theme = cx.theme();
        let pointer_busy = self.pointer_busy();
        let highlighted = self.suggestion.highlighted.min(suggestions.len() - 1);
        let name = suggestions[highlighted];
        let signature =
            autocomplete::arguments(name).map(|arguments| format!("{name}({arguments})"));
        let (origin_x, origin_y) = (
            f32::from(self.bounds.origin.x),
            f32::from(self.bounds.origin.y),
        );
        let viewport = window.viewport_size();
        let placed = placement::place(Request {
            rem: f32::from(window.rem_size()),
            cell: Rect {
                left: origin_x + left * self.zoom,
                top: origin_y + top * self.zoom,
                right: origin_x + right * self.zoom,
                bottom: origin_y + bottom * self.zoom,
            },
            view: Rect {
                left: origin_x,
                top: origin_y,
                right: origin_x + f32::from(self.bounds.size.width),
                bottom: origin_y + f32::from(self.bounds.size.height),
            },
            window_width: f32::from(viewport.width),
            window_height: f32::from(viewport.height),
            matches: suggestions.len(),
            hint: signature.is_some(),
            highlighted,
            first: self.suggestion.first.get(),
        });
        self.suggestion.first.set(placed.first);
        Some(deferred(
            div()
                .absolute()
                .left(px(placed.x - origin_x))
                .top(px(placed.y - origin_y))
                .w(px(placed.width))
                .h(px(placed.height))
                .py(rems(placement::LIST_PADDING_REMS))
                .bg(theme.popover)
                .border_1()
                .border_color(theme.border)
                .rounded(rems(placement::RADIUS_REMS))
                .shadow_md()
                .text_sm()
                .line_height(rems(placement::ROW_REMS))
                .text_color(theme.popover_foreground)
                .cursor_default()
                .when(!pointer_busy, |popover| {
                    popover
                        .occlude()
                        .on_mouse_move(|_, _, cx| cx.stop_propagation())
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .children(
                    suggestions
                        .into_iter()
                        .enumerate()
                        .skip(placed.first)
                        .take(placed.rows)
                        .map(|(index, name)| {
                            div()
                                .h(rems(placement::ROW_REMS))
                                .px(rems(placement::ROW_PADDING_REMS))
                                .line_height(rems(placement::ROW_REMS))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .when(index == highlighted, |row| {
                                    row.bg(theme.accent).text_color(theme.accent_foreground)
                                })
                                .child(name)
                        }),
                )
                .children(signature.map(|signature| {
                    div()
                        .mt(rems(placement::HINT_GAP_REMS))
                        .h(rems(placement::HINT_REMS))
                        .px(rems(placement::HINT_PADDING_REMS))
                        .pt(rems(placement::LIST_PADDING_REMS))
                        .border_t_1()
                        .border_color(theme.border)
                        .overflow_hidden()
                        .text_xs()
                        .line_height(rems(placement::HINT_LINE_REMS))
                        .text_color(theme.popover_foreground)
                        .child(
                            div()
                                .w_full()
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(signature),
                        )
                })),
        ))
    }

    fn render_painter_badge(&self, cx: &App) -> Option<impl IntoElement> {
        let position = self.pointer?;
        let local = (
            f32::from(position.x - self.bounds.origin.x),
            f32::from(position.y - self.bounds.origin.y),
        );
        let size = (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        );
        let resize_edge =
            self.resize_hover.is_some() || self.edge_drag.is_some() || self.scroll_drag.is_some();
        let (left, top) = painter_badge_origin(self.painter, local, size, resize_edge)?;
        let theme = cx.theme();
        let background = theme.background;
        let foreground = theme.foreground;
        let locked = self.painter == PainterMode::Locked;
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(22.0))
                .h(px(22.0))
                .rounded_full()
                .bg(background)
                .border_1()
                .border_color(foreground)
                .shadow_sm()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(IconNamed::path(IconName::Paintbrush))
                        .size(px(13.0))
                        .text_color(foreground),
                )
                .when(locked, |badge| {
                    badge.child(
                        div()
                            .absolute()
                            .right(px(-6.0))
                            .bottom(px(-6.0))
                            .w(px(13.0))
                            .h(px(13.0))
                            .rounded_full()
                            .bg(background)
                            .border_1()
                            .border_color(foreground)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(IconNamed::path(IconName::Lock))
                                    .size(px(8.0))
                                    .text_color(foreground),
                            ),
                    )
                }),
        )
    }

    pub fn merge_at(&self, pos: CellPos) -> Option<Range> {
        self.merges.iter().find(|m| m.contains(pos)).copied()
    }

    pub fn merges(&self) -> &[Range] {
        &self.merges
    }

    fn press_header(&mut self, line: Line, modifiers: &Modifiers, cx: &mut Context<Self>) {
        let (areas, anchor) = self.areas().pressed(line, Press::of(modifiers));
        self.header_drag = Some(anchor);
        self.place_areas(areas, cx);
    }

    fn drag_header(&mut self, anchor: Line, position: Point<Pixels>, cx: &mut Context<Self>) {
        let to = match (anchor, self.hit(position)) {
            (Line::Row(_), Hit::RowHeader(row)) => Line::Row(row),
            (Line::Row(_), Hit::Cell(pos)) => Line::Row(pos.row),
            (Line::Column(_), Hit::ColHeader(col)) => Line::Column(col),
            (Line::Column(_), Hit::Cell(pos)) => Line::Column(pos.col),
            _ => return,
        };
        let selection = self.areas().dragged(anchor, to).selection;
        if selection != self.selection {
            self.selection = selection;
            cx.emit(GridEvent::SelectionChanged);
            cx.notify();
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection = Selection {
            active: CellPos::new(RowIdx::default(), ColIdx::default()),
            corner: CellPos::new(RowIdx::LAST, ColIdx::LAST),
        };
        self.clear_extra_ranges();
        cx.emit(GridEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_column(&mut self, cx: &mut Context<Self>) {
        self.place_areas(self.areas().whole_columns(), cx);
    }

    pub fn select_row(&mut self, cx: &mut Context<Self>) {
        self.place_areas(self.areas().whole_rows(), cx);
    }

    // For a key pressed outside the grid that belongs to the cell being edited.
    pub fn type_in_editor(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.insert(text);
            self.suggestion.reset();
            cx.emit(GridEvent::EditChanged);
            cx.notify();
        }
    }

    pub fn insert_line_break(&mut self, cx: &mut Context<Self>) {
        // Alt+Enter starts a new line inside the cell being edited.
        if let Some(editor) = &mut self.editor {
            editor.insert("\n");
            cx.emit(GridEvent::EditChanged);
            cx.notify();
        }
    }

    pub fn cycle_reference(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(editor) = &mut self.editor else {
            return false;
        };
        if let Some((text, caret)) = formula_refs::cycle_reference(&editor.text, editor.caret) {
            editor.text = text;
            editor.caret = caret;
            editor.point = None;
            cx.emit(GridEvent::EditChanged);
            cx.notify();
        }
        true
    }

    pub fn edit_cell(&mut self, cx: &mut Context<Self>) {
        match &mut self.editor {
            Some(editor) => {
                editor.mode = match editor.mode {
                    EditMode::Enter => EditMode::Edit,
                    EditMode::Edit => EditMode::Enter,
                };
                cx.notify();
            }
            None => cx.emit(GridEvent::EditRequested(self.selection.active)),
        }
    }

    fn after_commit_move(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let range = self.selection.range();
        if range.cell_count() > 1 && range.contains(self.selection.active) {
            let next = cycle_within(range, self.selection.active, direction);
            self.selection.active = next;
            self.clear_extra_ranges();
            self.scroll_into_view(next, cx);
            cx.emit(GridEvent::SelectionChanged);
            cx.notify();
        } else {
            self.move_active(direction, cx);
        }
    }
}

enum Hit {
    Corner,
    RowHeader(RowIdx),
    ColHeader(ColIdx),
    Cell(CellPos),
}

// What a right click selects first, so the menu acts on what it was opened over. A cell
// inside any selected area keeps the whole selection; a header does when it lies in a whole
// row or whole column area of its own axis, whichever area that is.
fn right_click_selection(
    hit: &Hit,
    range: Range,
    extra_areas: &[Range],
) -> Option<(CellPos, CellPos)> {
    let areas = || std::iter::once(&range).chain(extra_areas);
    let in_whole_rows = |row: RowIdx| {
        areas()
            .any(|area| spans_all_columns(area) && (area.start.row..=area.end.row).contains(&row))
    };
    let in_whole_cols = |col: ColIdx| {
        areas().any(|area| spans_all_rows(area) && (area.start.col..=area.end.col).contains(&col))
    };
    match *hit {
        Hit::Cell(pos) if !areas().any(|area| area.contains(pos)) => Some((pos, pos)),
        Hit::RowHeader(row) if !in_whole_rows(row) => Some((
            CellPos::new(row, ColIdx::default()),
            CellPos::new(row, ColIdx::LAST),
        )),
        Hit::ColHeader(col) if !in_whole_cols(col) => Some((
            CellPos::new(RowIdx::default(), col),
            CellPos::new(RowIdx::LAST, col),
        )),
        Hit::Corner | Hit::Cell(_) | Hit::RowHeader(_) | Hit::ColHeader(_) => None,
    }
}

fn cell_of(hit: &Hit) -> Option<CellPos> {
    match hit {
        Hit::Cell(pos) => Some(*pos),
        Hit::Corner | Hit::RowHeader(_) | Hit::ColHeader(_) => None,
    }
}

fn menu_target_of(hit: &Hit) -> MenuTarget {
    match hit {
        Hit::RowHeader(_) => MenuTarget::RowHeader,
        Hit::ColHeader(_) => MenuTarget::ColumnHeader,
        Hit::Corner | Hit::Cell(_) => MenuTarget::Cells,
    }
}

pub fn step(pos: CellPos, direction: Direction, amount: i64) -> CellPos {
    match direction {
        Direction::Up => CellPos::new(pos.row.offset(-amount), pos.col),
        Direction::Down => CellPos::new(pos.row.offset(amount), pos.col),
        Direction::Left => CellPos::new(pos.row, pos.col.offset(-amount)),
        Direction::Right => CellPos::new(pos.row, pos.col.offset(amount)),
    }
}

// Enter and Tab walk inside a multi-cell selection and wrap, as Excel does.
fn cycle_within(range: Range, pos: CellPos, direction: Direction) -> CellPos {
    let (r0, r1) = (range.start.row.get(), range.end.row.get());
    let (c0, c1) = (range.start.col.get(), range.end.col.get());
    let (mut r, mut c) = (pos.row.get(), pos.col.get());
    match direction {
        Direction::Down => {
            if r < r1 {
                r += 1;
            } else {
                r = r0;
                c = if c < c1 { c + 1 } else { c0 };
            }
        }
        Direction::Right => {
            if c < c1 {
                c += 1;
            } else {
                c = c0;
                r = if r < r1 { r + 1 } else { r0 };
            }
        }
        Direction::Up => {
            if r > r0 {
                r -= 1;
            } else {
                r = r1;
                c = if c > c0 { c - 1 } else { c1 };
            }
        }
        Direction::Left => {
            if c > c0 {
                c -= 1;
            } else {
                c = c1;
                r = if r > r0 { r - 1 } else { r1 };
            }
        }
    }
    CellPos::new(RowIdx::clamped(i64::from(r)), ColIdx::clamped(i64::from(c)))
}

fn prev_boundary(text: &str, caret: usize) -> usize {
    text[..caret]
        .char_indices()
        .next_back()
        .map_or(0, |(i, _)| i)
}

fn next_boundary(text: &str, caret: usize) -> usize {
    text[caret..]
        .chars()
        .next()
        .map_or(caret, |c| caret + c.len_utf8())
}

fn active_description(formula: &SharedString, note: &SharedString) -> SharedString {
    match (formula.is_empty(), note.is_empty()) {
        (true, true) => SharedString::default(),
        (false, true) => formula.clone(),
        (true, false) => note.clone(),
        (false, false) => SharedString::from(format!("{formula}, {note}")),
    }
}

impl Render for Grid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Frame {
            layout: self.layout.clone(),
            cells: self.cells.clone(),
            center_runs: self.center_runs.clone(),
            shown_rows: self.shown_rows.clone(),
            shown_cols: self.shown_cols.clone(),
            selection: self.selection.range(),
            extra_selections: Arc::clone(&self.extra_ranges),
            active: self.selection.active,
            editor: self.editor.clone(),
            marquee: Arc::clone(&self.marquee),
            pending: self.pending,
            review_marks: self.review_marks.clone(),
            note_marks: self.note_marks.clone(),
            note_outline: self.note_outline,
            fill_target: self.fill_target,
            zoom: self.zoom,
            focused: self.focus.is_focused(window),
            colors: self.colors,
            row_header: self.row_header(),
            header_height: self.header_height(),
            gridlines: !self.hidden.gridlines,
            headings: !self.hidden.headings,
            filter: self.filter.clone(),
            filter_open: self.filter_open,
            filter_hover: self.filter_hover,
            frozen_rows: self.frozen_rows,
            frozen_cols: self.frozen_cols,
            merges: self.merges.clone(),
            font: cx.theme().font_family.clone(),
            formula_refs: self
                .editor
                .as_ref()
                .map(|editor| formula_refs::references(&editor.text))
                .unwrap_or_default(),
        };
        let weak = cx.entity().downgrade();
        let last_paint = self.last_paint.clone();
        let (vertical, horizontal) = (self.bar_of(Axis::Vertical), self.bar_of(Axis::Horizontal));
        let active = self.selection.active;
        let active_text = self
            .cells
            .get(&active)
            .map(|cell| cell.text.clone())
            .unwrap_or_default();
        let active_label = if active_text.is_empty() {
            format!("{active}, blank")
        } else {
            format!("{active}, {active_text}")
        };
        let active_label = if self.review_marks.contains(&active) {
            format!("{active_label}, changed by an agent")
        } else {
            active_label
        };
        let mut key_context = KeyContext::default();
        key_context.add("Grid");
        if self.painter != PainterMode::Off {
            key_context.add("FormatPainter");
        }
        let fill_cursor = if self.fill_target.is_some()
            && self.fill_gesture == FillGesture::Toggled
            && self.fill_gesture_counts
        {
            CursorStyle::DragCopy
        } else {
            CursorStyle::Crosshair
        };
        let painter_cursor = self.painter != PainterMode::Off
            && self.scroll_drag.is_none()
            && self.edge_drag.is_none()
            && self.resize_hover.is_none()
            && self.pointer.is_none_or(|position| {
                let local = (
                    f32::from(position.x - self.bounds.origin.x),
                    f32::from(position.y - self.bounds.origin.y),
                );
                let size = (
                    f32::from(self.bounds.size.width),
                    f32::from(self.bounds.size.height),
                );
                painter_badge_origin(self.painter, local, size, false).is_some()
            });
        div()
            .id("grid")
            .relative()
            .role(Role::Grid)
            .aria_label(self.label.clone())
            .key_context(key_context)
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .on_action(cx.listener(|g, _: &MoveUp, _, cx| g.navigate(Direction::Up, false, cx)))
            .on_action(cx.listener(|g, _: &MoveDown, _, cx| g.navigate(Direction::Down, false, cx)))
            .on_action(cx.listener(|g, _: &MoveLeft, _, cx| g.navigate(Direction::Left, false, cx)))
            .on_action(
                cx.listener(|g, _: &MoveRight, _, cx| g.navigate(Direction::Right, false, cx)),
            )
            .on_action(cx.listener(|g, _: &SelectUp, _, cx| g.navigate(Direction::Up, true, cx)))
            .on_action(
                cx.listener(|g, _: &SelectDown, _, cx| g.navigate(Direction::Down, true, cx)),
            )
            .on_action(
                cx.listener(|g, _: &SelectLeft, _, cx| g.navigate(Direction::Left, true, cx)),
            )
            .on_action(
                cx.listener(|g, _: &SelectRight, _, cx| g.navigate(Direction::Right, true, cx)),
            )
            .on_action(cx.listener(|g, _: &JumpUp, _, cx| g.jump(Direction::Up, false, cx)))
            .on_action(cx.listener(|g, _: &JumpDown, _, cx| g.jump(Direction::Down, false, cx)))
            .on_action(cx.listener(|g, _: &JumpLeft, _, cx| g.jump(Direction::Left, false, cx)))
            .on_action(cx.listener(|g, _: &JumpRight, _, cx| g.jump(Direction::Right, false, cx)))
            .on_action(cx.listener(|g, _: &JumpSelectUp, _, cx| g.jump(Direction::Up, true, cx)))
            .on_action(
                cx.listener(|g, _: &JumpSelectDown, _, cx| g.jump(Direction::Down, true, cx)),
            )
            .on_action(
                cx.listener(|g, _: &JumpSelectLeft, _, cx| g.jump(Direction::Left, true, cx)),
            )
            .on_action(
                cx.listener(|g, _: &JumpSelectRight, _, cx| g.jump(Direction::Right, true, cx)),
            )
            .on_action(cx.listener(|g, _: &RowStart, _, cx| g.row_start(false, cx)))
            .on_action(cx.listener(|g, _: &EditorLineEnd, _, cx| g.editor_line_end(cx)))
            .on_action(cx.listener(|g, _: &SelectRowStart, _, cx| g.row_start(true, cx)))
            .on_action(cx.listener(|g, _: &ScrollToActive, _, cx| g.scroll_to_active(cx)))
            .on_action(cx.listener(|g, _: &SheetStart, _, cx| g.sheet_start(false, cx)))
            .on_action(cx.listener(|g, _: &SelectSheetStart, _, cx| g.sheet_start(true, cx)))
            .on_action(cx.listener(|g, _: &SheetEnd, _, cx| g.sheet_end(false, cx)))
            .on_action(cx.listener(|g, _: &SelectSheetEnd, _, cx| g.sheet_end(true, cx)))
            .on_action(cx.listener(|g, _: &PageDown, _, cx| g.page(true, false, cx)))
            .on_action(cx.listener(|g, _: &PageUp, _, cx| g.page(false, false, cx)))
            .on_action(cx.listener(|g, _: &SelectPageDown, _, cx| g.page(true, true, cx)))
            .on_action(cx.listener(|g, _: &SelectPageUp, _, cx| g.page(false, true, cx)))
            .on_action(cx.listener(|g, _: &SelectAll, _, cx| g.select_all(cx)))
            .on_action(cx.listener(|g, _: &SelectColumn, _, cx| g.select_column(cx)))
            .on_action(cx.listener(|g, _: &SelectRow, _, cx| g.select_row(cx)))
            .on_action(cx.listener(|g, _: &ConfirmInSelection, _, cx| {
                // Excel's Ctrl+Enter: the entry goes into every selected cell and the
                // selection stays.
                g.commit_to_selection(cx)
            }))
            .on_action(cx.listener(|g, _: &InsertLineBreak, _, cx| g.insert_line_break(cx)))
            .on_action(cx.listener(|g, _: &CycleReference, _, cx| {
                // Outside the editor F4 is Excel's "repeat", which the app handles.
                if !g.cycle_reference(cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|g, _: &EditCell, _, cx| g.edit_cell(cx)))
            .on_action(cx.listener(|g, _: &ConfirmDown, _, cx| g.confirm(Direction::Down, cx)))
            .on_action(cx.listener(|g, _: &ConfirmUp, _, cx| g.confirm(Direction::Up, cx)))
            .on_action(cx.listener(|g, _: &ConfirmRight, _, cx| g.confirm(Direction::Right, cx)))
            .on_action(cx.listener(|g, _: &ConfirmLeft, _, cx| g.confirm(Direction::Left, cx)))
            .on_action(cx.listener(|g, _: &Cancel, _, cx| {
                if g.editor.is_some() {
                    g.cancel_fill(cx);
                    g.cancel_edit(cx);
                    g.set_marquee(&[], cx);
                    return;
                }
                if g.painter != PainterMode::Off {
                    g.painter = PainterMode::Off;
                    g.painting_drag = None;
                    g.set_marquee(&[], cx);
                    cx.emit(GridEvent::FormatPainterCancelled);
                    return;
                }
                if g.fill_target.is_none() && g.marquee.is_empty() {
                    cx.propagate();
                    return;
                }
                g.cancel_fill(cx);
                g.set_marquee(&[], cx);
            }))
            .on_action(
                cx.listener(|g, _: &DeleteForward, _, cx| match &mut g.editor {
                    Some(editor) => {
                        let end = next_boundary(&editor.text, editor.caret);
                        editor.text.replace_range(editor.caret..end, "");
                        editor.point = None;
                        g.suggestion.reset();
                        cx.emit(GridEvent::EditChanged);
                        cx.notify();
                    }
                    None => cx.emit(GridEvent::ClearRequested(g.selected_areas())),
                }),
            )
            .on_action(cx.listener(|g, _: &DeleteBackward, _, cx| {
                match &mut g.editor {
                    Some(editor) => {
                        let start = prev_boundary(&editor.text, editor.caret);
                        editor.text.replace_range(start..editor.caret, "");
                        editor.caret = start;
                        editor.point = None;
                        g.suggestion.reset();
                    }
                    None => {
                        let pos = g.selection.active;
                        g.editor = Some(Editor {
                            pos,
                            text: String::new(),
                            caret: 0,
                            mode: EditMode::Enter,
                            point: None,
                            stored: None,
                            left_as: None,
                            opened_as: None,
                        });
                    }
                }
                cx.emit(GridEvent::EditChanged);
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_hover(cx.listener(|g, hovered: &bool, _, cx| {
                if *hovered {
                    return;
                }
                g.update_note_hover(None, cx);
                if g.fill_target.is_none() {
                    g.change_fill(cx, |grid| grid.fill_hover = false);
                }
                if g.pointer.take().is_some() && g.painter != PainterMode::Off {
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_modifiers_changed(cx.listener(|g, event: &ModifiersChangedEvent, _, cx| {
                if g.fill_target.is_some() {
                    let gesture = FillGesture::of(&event.modifiers);
                    g.change_fill(cx, |grid| grid.fill_gesture = gesture);
                }
            }))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .debug_selector(|| "grid".to_string())
            .when(
                painter_cursor || self.fill_hover || self.fill_target.is_some(),
                |grid| grid.cursor(fill_cursor),
            )
            .when_some(
                self.edge_drag.map(|drag| drag.edge).or(self.resize_hover),
                |grid, edge| {
                    grid.cursor(match edge {
                        Edge::Column(_) => CursorStyle::ResizeLeftRight,
                        Edge::Row(_) => CursorStyle::ResizeUpDown,
                    })
                },
            )
            .child(
                div()
                    .id((
                        "active-cell",
                        active.row.get() as u64 * 16_384 + u64::from(active.col.get()),
                    ))
                    .role(Role::Cell)
                    .aria_label(active_label)
                    .aria_description(self.active_description.clone())
                    .aria_selected(true)
                    .absolute()
                    .size_0(),
            )
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let weak = weak.clone();
                        cx.defer(move |cx| {
                            if let Err(error) = weak.update(cx, |g, cx| g.set_bounds(bounds, cx)) {
                                tracing::debug!(%error, "grid dropped before layout");
                            }
                        });
                        bounds
                    },
                    move |bounds, _, window, cx| {
                        let started = Instant::now();
                        paint::paint(&frame, bounds, window, cx);
                        scrollbar::paint(vertical, horizontal, bounds, window, cx);
                        last_paint.set(started.elapsed());
                    },
                )
                .size_full(),
            )
            .children(self.render_suggestions(window, cx))
            .children(self.render_filter_buttons(cx))
            .children(self.render_painter_badge(cx))
            .children(self.render_size_tip(cx))
    }
}

impl Grid {
    // Excel returns Enter to the column where a row of Tab entries began.
    fn confirm(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if direction == Direction::Right && self.accept_suggestion(cx) {
            return;
        }
        if !self.commit_edit(cx) {
            return;
        }
        let single = self.selection.range().cell_count() == 1;
        let active = self.selection.active;
        match (direction, self.tab_start) {
            (Direction::Right, _) if single => {
                let start = self.tab_start.unwrap_or(active.col);
                self.after_commit_move(direction, cx);
                self.tab_start = Some(start);
            }
            (Direction::Down, Some(col)) if single => {
                let pos = CellPos::new(active.row.offset(1), col);
                self.select(pos, pos, cx);
            }
            _ => {
                self.tab_start = None;
                self.after_commit_move(direction, cx);
            }
        }
    }

    fn jump(&mut self, direction: Direction, extend: bool, cx: &mut Context<Self>) {
        if !self.commit_edit(cx) {
            return;
        }
        cx.emit(GridEvent::Jump { direction, extend });
    }

    fn row_start(&mut self, extend: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.caret = editor_lines::line_start(&editor.text, editor.caret);
            cx.notify();
            return;
        }
        let moving = if extend {
            self.selection.corner
        } else {
            self.selection.active
        };
        let target = CellPos::new(moving.row, ColIdx::default());
        let selection = moved_selection(self.selection, extend, target);
        self.select(selection.active, selection.corner, cx);
    }

    fn editor_line_end(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.caret = editor_lines::line_end(&editor.text, editor.caret);
            cx.notify();
        }
    }

    pub fn scroll_to_active(&mut self, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        self.scroll_into_view(self.selection.active, cx);
    }

    fn sheet_start(&mut self, extend: bool, cx: &mut Context<Self>) {
        let selection = moved_selection(self.selection, extend, CellPos::default());
        self.select(selection.active, selection.corner, cx);
    }

    fn sheet_end(&mut self, extend: bool, cx: &mut Context<Self>) {
        cx.emit(GridEvent::EndRequested { extend });
        self.dragging = false;
    }
}

impl Grid {
    pub fn filter(&self) -> Option<&FilterBar> {
        self.filter.as_deref()
    }

    pub fn set_filter_open(&mut self, col: Option<ColIdx>, cx: &mut Context<Self>) {
        if self.filter_open != col {
            self.filter_open = col;
            cx.notify();
        }
    }

    // The cell as drawn, in the grid's own pixels.
    fn cell_rect(&self, pos: CellPos) -> Option<ButtonRect> {
        let right = self.col_right(pos.col)?;
        let bottom = self.row_bottom(pos.row)?;
        let (width, height) = (
            self.layout.col_width(pos.col),
            self.layout.row_height(pos.row),
        );
        Some(ButtonRect {
            x: (right - width) * self.zoom,
            y: (bottom - height) * self.zoom,
            width: width * self.zoom,
            height: height * self.zoom,
        })
    }

    // Where a column's filter list hangs from, in window coordinates: the button, or the
    // header cell when the column is too narrow for one. `None` while it is scrolled out.
    pub fn filter_anchor(&self, col: ColIdx) -> Option<Bounds<Pixels>> {
        let bar = self.filter.as_deref()?;
        let cell = self.cell_rect(CellPos::new(bar.header_row(), col))?;
        let area = filter_button::button_box(cell, self.zoom).unwrap_or(cell);
        Some(Bounds::new(
            point(
                self.bounds.origin.x + px(area.x),
                self.bounds.origin.y + px(area.y),
            ),
            size(px(area.width), px(area.height)),
        ))
    }

    // One transparent control over each button: it gives the pointer its hit area, the
    // tooltip and the accessible name; the button itself is drawn with the cells.
    fn render_filter_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(bar) = self.filter.as_deref() else {
            return Vec::new();
        };
        let frozen = (0..self.frozen_cols).map(|col| ColIdx::clamped(i64::from(col)));
        let mut buttons = Vec::new();
        for col in frozen.chain(self.shown_cols.iter().copied()) {
            if !bar.has_button(col) {
                continue;
            }
            let Some(cell) = self.cell_rect(CellPos::new(bar.header_row(), col)) else {
                continue;
            };
            let Some(button) = filter_button::button_box(cell, self.zoom) else {
                continue;
            };
            let hit = filter_button::hit_area(cell, button);
            let label = bar.label(col).cloned().unwrap_or_default();
            let tip = label.clone();
            buttons.push(
                div()
                    .id(("filter-button", u64::from(col.get())))
                    .role(Role::Button)
                    .aria_label(label)
                    .absolute()
                    .left(px(hit.x))
                    .top(px(hit.y))
                    .w(px(hit.width))
                    .h(px(hit.height))
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_hover(cx.listener(move |grid, hovered: &bool, _, cx| {
                        if *hovered {
                            grid.update_note_hover(None, cx);
                        }
                        let next = if *hovered {
                            Some(col)
                        } else {
                            grid.filter_hover.filter(|hover| *hover != col)
                        };
                        if grid.filter_hover != next {
                            grid.filter_hover = next;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |grid, _: &MouseDownEvent, window, cx| {
                            window.focus(&grid.focus, cx);
                            cx.stop_propagation();
                            if grid.commit_edit(cx) {
                                cx.emit(GridEvent::FilterButton(col));
                            }
                        }),
                    )
                    .into_any_element(),
            );
        }
        buttons
    }
}

pub const MAX_TYPED_PREVIEW_CELLS: u64 = 10_000;
// More frozen panes than any screen can show would only make every frame and refresh
// walk panes that cannot be seen, as Excel stops them at the window size.
const MAX_FROZEN_ROWS: u32 = 200;
const MAX_FROZEN_COLS: u16 = 100;

fn moved_selection(selection: Selection, extend: bool, target: CellPos) -> Selection {
    if extend {
        Selection {
            active: selection.active,
            corner: target,
        }
    } else {
        Selection {
            active: target,
            corner: target,
        }
    }
}

fn shown_contains(rows: &[RowIdx], cols: &[ColIdx], pos: CellPos) -> bool {
    rows.binary_search(&pos.row).is_ok() && cols.binary_search(&pos.col).is_ok()
}

fn capped_frozen(rows: u32, cols: u16) -> (u32, u16) {
    (rows.min(MAX_FROZEN_ROWS), cols.min(MAX_FROZEN_COLS))
}

// A formula keeps its last value: its typed text is not what the cell will show.
pub fn typed_preview(existing: Option<&GridCell>, text: &SharedString) -> Option<GridCell> {
    if text.starts_with('=') {
        return None;
    }
    let kind = if text.is_empty() {
        ValueKind::Empty
    } else if text.trim().parse::<f64>().is_ok_and(f64::is_finite) {
        ValueKind::Number
    } else {
        ValueKind::Text
    };
    Some(GridCell {
        text: text.clone(),
        kind,
        style: existing.map(|cell| cell.style.clone()).unwrap_or_default(),
        number_as_text: false,
    })
}

// `rows` carries a margin above and below the viewport, so a short scroll while the
// workbook is busy still lands on cached values. Hidden lines split the ranges.
pub fn cached_ranges(
    rows: &[RowIdx],
    cols: &[ColIdx],
    frozen_rows: u32,
    frozen_cols: u16,
) -> Vec<Range> {
    let row_runs = runs(rows.iter().map(|row| row.get()));
    let col_runs = runs(cols.iter().map(|col| u32::from(col.get())));
    let row_pair =
        |(first, last): (u32, u32)| (RowIdx::clamped(first.into()), RowIdx::clamped(last.into()));
    let col_pair =
        |(first, last): (u32, u32)| (ColIdx::clamped(first.into()), ColIdx::clamped(last.into()));
    let frozen_row_last = RowIdx::clamped(i64::from(frozen_rows) - 1);
    let frozen_col_last = ColIdx::clamped(i64::from(frozen_cols) - 1);
    let zero = CellPos::default();
    let mut ranges = Vec::new();
    for rows in row_runs.iter().copied().map(row_pair) {
        for cols in col_runs.iter().copied().map(col_pair) {
            ranges.push(Range::new(
                CellPos::new(rows.0, cols.0),
                CellPos::new(rows.1, cols.1),
            ));
        }
        if frozen_cols > 0 {
            ranges.push(Range::new(
                CellPos::new(rows.0, zero.col),
                CellPos::new(rows.1, frozen_col_last),
            ));
        }
    }
    if frozen_rows > 0 {
        for cols in col_runs.iter().copied().map(col_pair) {
            ranges.push(Range::new(
                CellPos::new(zero.row, cols.0),
                CellPos::new(frozen_row_last, cols.1),
            ));
        }
    }
    if frozen_rows > 0 && frozen_cols > 0 {
        ranges.push(Range::new(
            zero,
            CellPos::new(frozen_row_last, frozen_col_last),
        ));
    }
    ranges
}

// Only consecutive lines share a range. Reading a hidden row costs more than one more
// range does, and a filter that leaves one row in twenty would read twenty times the rows.
fn runs(indices: impl Iterator<Item = u32>) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for index in indices {
        match runs.last_mut() {
            Some((_, last)) if last.checked_add(1) == Some(index) => *last = index,
            _ => runs.push((index, index)),
        }
    }
    runs
}

// A whole column spans every row and a whole row every column: such a selection is
// revealed only along the other axis, so the view stays put as in Excel.
fn reveal_axes(active: CellPos, corner: CellPos) -> (Option<RowIdx>, Option<ColIdx>) {
    let spans = |a: u32, b: u32, last: u32| a.min(b) == 0 && a.max(b) == last;
    let whole_column = spans(active.row.get(), corner.row.get(), RowIdx::LAST.get());
    let whole_row = spans(
        u32::from(active.col.get()),
        u32::from(corner.col.get()),
        u32::from(ColIdx::LAST.get()),
    );
    (
        (!whole_column).then_some(corner.row),
        (!whole_row).then_some(corner.col),
    )
}

#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod zoom_tests;

#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod note_tests;

#[cfg(test)]
mod editor_tests;

#[cfg(test)]
mod tests {
    use super::{
        Direction, GridCell, HEADER_HEIGHT, Headers, Hidden, MAX_FROZEN_COLS, MAX_FROZEN_ROWS,
        PainterMode, Region, Selection, active_description, cached_ranges, capped_frozen, cell_of,
        cycle_within, menu_target_of, moved_selection, next_boundary, painter_badge_origin,
        pane_extent, prev_boundary, region_at, reveal_axes, right_click_selection,
        row_header_width, shown_contains, typed_preview,
    };
    use super::{Hit, MenuTarget};
    use zenkai_types::{CellPos, CellStyle, ColIdx, Range, RowIdx, ValueKind};

    fn pos(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    const HEADINGS_HIDDEN: Hidden = Hidden {
        gridlines: false,
        headings: true,
    };

    #[test]
    fn a_right_click_outside_the_first_area_selects_the_cell_under_it() {
        let first = Range::new(pos("A1"), pos("B2"));
        assert_eq!(
            right_click_selection(&Hit::Cell(pos("D4")), first, &[]),
            Some((pos("D4"), pos("D4")))
        );
        assert_eq!(
            right_click_selection(&Hit::Cell(pos("B2")), first, &[]),
            None
        );
    }

    #[test]
    fn a_right_click_inside_an_extra_area_keeps_every_area_selected() {
        let first = Range::new(pos("A1"), pos("B2"));
        let extra = [Range::new(pos("D4"), pos("E5"))];
        assert_eq!(
            right_click_selection(&Hit::Cell(pos("E5")), first, &extra),
            None
        );
        assert_eq!(
            right_click_selection(&Hit::Cell(pos("G7")), first, &extra),
            Some((pos("G7"), pos("G7")))
        );
    }

    #[test]
    fn a_right_click_on_a_header_outside_the_selected_rows_or_columns_selects_it() {
        let rows = Range::new(
            CellPos::new(RowIdx::clamped(0), ColIdx::default()),
            CellPos::new(RowIdx::clamped(1), ColIdx::LAST),
        );
        assert_eq!(
            right_click_selection(&Hit::RowHeader(RowIdx::clamped(1)), rows, &[]),
            None
        );
        assert_eq!(
            right_click_selection(&Hit::RowHeader(RowIdx::clamped(5)), rows, &[]),
            Some((
                CellPos::new(RowIdx::clamped(5), ColIdx::default()),
                CellPos::new(RowIdx::clamped(5), ColIdx::LAST)
            ))
        );
        assert_eq!(
            right_click_selection(&Hit::ColHeader(ColIdx::clamped(2)), rows, &[]),
            Some((
                CellPos::new(RowIdx::default(), ColIdx::clamped(2)),
                CellPos::new(RowIdx::LAST, ColIdx::clamped(2))
            ))
        );
        assert_eq!(right_click_selection(&Hit::Corner, rows, &[]), None);
    }

    #[test]
    fn a_right_click_on_a_header_in_any_whole_line_area_keeps_every_area() {
        let columns = |first: u16, last: u16| {
            Range::new(
                CellPos::new(RowIdx::default(), ColIdx::clamped(i64::from(first))),
                CellPos::new(RowIdx::LAST, ColIdx::clamped(i64::from(last))),
            )
        };
        let row = Range::new(
            CellPos::new(RowIdx::clamped(2), ColIdx::default()),
            CellPos::new(RowIdx::clamped(2), ColIdx::LAST),
        );
        let extras = [columns(1, 2), columns(5, 5)];
        let hit = |col: u16| Hit::ColHeader(ColIdx::clamped(i64::from(col)));
        assert_eq!(
            right_click_selection(&hit(5), columns(0, 0), &extras),
            None,
            "a column of the last area added"
        );
        assert_eq!(right_click_selection(&hit(2), columns(0, 0), &extras), None);
        assert_eq!(
            right_click_selection(&hit(3), columns(0, 0), &extras),
            Some((
                CellPos::new(RowIdx::default(), ColIdx::clamped(3)),
                CellPos::new(RowIdx::LAST, ColIdx::clamped(3))
            ))
        );
        assert_eq!(
            right_click_selection(&hit(1), row, &[]),
            Some((
                CellPos::new(RowIdx::default(), ColIdx::clamped(1)),
                CellPos::new(RowIdx::LAST, ColIdx::clamped(1))
            )),
            "a selected row does not count as selecting a column"
        );
    }

    #[test]
    fn shown_headings_take_their_room() {
        let last = RowIdx::clamped(999);
        let headers = Headers::of(Hidden::default(), last);
        assert_eq!(headers.height, HEADER_HEIGHT);
        assert_eq!(headers.width, row_header_width(last));
    }

    #[test]
    fn hidden_headings_give_back_whatever_room_they_had() {
        for last in [RowIdx::clamped(9), RowIdx::clamped(999_999)] {
            let headers = Headers::of(HEADINGS_HIDDEN, last);
            assert_eq!((headers.height, headers.width), (0.0, 0.0));
        }
        let wide = Headers::of(Hidden::default(), RowIdx::clamped(999_999));
        assert!(wide.width > 48.0);
    }

    #[test]
    fn hidden_gridlines_keep_the_headings() {
        let hidden = Hidden {
            gridlines: true,
            headings: false,
        };
        let headers = Headers::of(hidden, RowIdx::clamped(9));
        assert_eq!(headers.height, HEADER_HEIGHT);
    }

    #[test]
    fn a_press_in_the_top_left_corner_hits_a_cell_when_headings_are_hidden() {
        let shown = Headers::of(Hidden::default(), RowIdx::clamped(9));
        let hidden = Headers::of(HEADINGS_HIDDEN, RowIdx::clamped(9));
        assert_eq!(region_at(1.0, 1.0, shown), Region::Corner);
        assert_eq!(region_at(1.0, 30.0, shown), Region::RowHeader);
        assert_eq!(region_at(60.0, 1.0, shown), Region::ColHeader);
        assert_eq!(region_at(60.0, 30.0, shown), Region::Body);
        for (x, y) in [(0.0, 0.0), (1.0, 1.0), (1.0, 30.0), (60.0, 1.0)] {
            assert_eq!(region_at(x, y, hidden), Region::Body, "{x},{y}");
        }
    }

    #[test]
    fn the_scrolling_pane_grows_by_the_room_the_headings_gave_back() {
        let bounds = (800.0, 600.0);
        let shown = Headers::of(Hidden::default(), RowIdx::clamped(9));
        let hidden = Headers::of(HEADINGS_HIDDEN, RowIdx::clamped(9));
        let (shown_w, shown_h) = pane_extent(bounds, 1.0, shown, (0.0, 0.0));
        let (hidden_w, hidden_h) = pane_extent(bounds, 1.0, hidden, (0.0, 0.0));
        assert!((hidden_w - shown_w - shown.width).abs() < 1e-3);
        assert!((hidden_h - shown_h - shown.height).abs() < 1e-3);
        let (frozen_w, frozen_h) = pane_extent(bounds, 2.0, hidden, (100.0, 40.0));
        let (plain_w, plain_h) = pane_extent(bounds, 2.0, hidden, (0.0, 0.0));
        assert!((plain_w - frozen_w - 100.0).abs() < 1e-3);
        assert!((plain_h - frozen_h - 40.0).abs() < 1e-3);
    }

    #[test]
    fn the_menu_follows_what_the_right_click_landed_on() {
        let row = Hit::RowHeader(RowIdx::default());
        let col = Hit::ColHeader(ColIdx::default());
        assert_eq!(menu_target_of(&row), MenuTarget::RowHeader);
        assert_eq!(menu_target_of(&col), MenuTarget::ColumnHeader);
        assert_eq!(menu_target_of(&Hit::Corner), MenuTarget::Cells);
        assert_eq!(menu_target_of(&Hit::Cell(pos("B2"))), MenuTarget::Cells);
    }

    #[test]
    fn only_a_cell_hit_names_a_cell() {
        assert_eq!(cell_of(&Hit::Cell(pos("B2"))), Some(pos("B2")));
        assert_eq!(cell_of(&Hit::Corner), None);
        assert_eq!(cell_of(&Hit::RowHeader(RowIdx::default())), None);
        assert_eq!(cell_of(&Hit::ColHeader(ColIdx::default())), None);
    }

    #[test]
    fn a_cell_past_hidden_lines_is_on_screen_by_its_absolute_index() {
        let rows: Vec<RowIdx> = (500..540).map(RowIdx::clamped).collect();
        let cols: Vec<ColIdx> = (30..50).map(ColIdx::clamped).collect();
        assert!(shown_contains(&rows, &cols, pos("AF501")));
        assert!(!shown_contains(&rows, &cols, pos("A1")));
        assert!(!shown_contains(&rows, &cols, pos("AF541")));
        assert!(!shown_contains(&rows, &cols, pos("A501")));
    }

    #[test]
    fn a_whole_column_is_revealed_horizontally_only() {
        let (row, col) = reveal_axes(CellPos::new(RowIdx::default(), ColIdx::clamped(5)), {
            CellPos::new(RowIdx::LAST, ColIdx::clamped(5))
        });
        assert_eq!(row, None);
        assert_eq!(col, Some(ColIdx::clamped(5)));
    }

    #[test]
    fn a_whole_row_is_revealed_vertically_only() {
        let (row, col) = reveal_axes(
            CellPos::new(RowIdx::clamped(7), ColIdx::default()),
            CellPos::new(RowIdx::clamped(7), ColIdx::LAST),
        );
        assert_eq!(row, Some(RowIdx::clamped(7)));
        assert_eq!(col, None);
    }

    #[test]
    fn ordinary_selections_are_revealed_on_both_axes() {
        let (row, col) = reveal_axes(pos("A1"), pos("C9"));
        assert_eq!(row, Some(pos("C9").row));
        assert_eq!(col, Some(pos("C9").col));
    }

    #[test]
    fn select_all_is_revealed_on_neither_axis() {
        let last = CellPos::new(RowIdx::LAST, ColIdx::LAST);
        assert_eq!(reveal_axes(CellPos::default(), last), (None, None));
    }

    fn selection(active: &str, corner: &str) -> Selection {
        Selection {
            active: pos(active),
            corner: pos(corner),
        }
    }

    #[test]
    fn a_plain_move_collapses_the_selection_onto_the_target() {
        let moved = moved_selection(selection("B2", "D4"), false, pos("A1"));
        assert_eq!(moved, selection("A1", "A1"));
    }

    #[test]
    fn an_extended_move_keeps_the_anchor_and_moves_the_corner() {
        let moved = moved_selection(selection("C5", "E7"), true, pos("A1"));
        assert_eq!(moved, selection("C5", "A1"));
    }

    #[test]
    fn extending_to_the_row_start_keeps_the_corner_row() {
        let from = selection("C5", "E7");
        let target = CellPos::new(from.corner.row, ColIdx::default());
        assert_eq!(moved_selection(from, true, target), selection("C5", "A7"));
    }

    #[test]
    fn extending_to_the_used_end_keeps_the_anchor() {
        let moved = moved_selection(selection("B2", "B2"), true, pos("F40"));
        assert_eq!(moved, selection("B2", "F40"));
        assert_eq!(moved.range(), Range::new(pos("B2"), pos("F40")));
    }

    #[test]
    fn enter_wraps_inside_selection() {
        let range = Range::new(pos("A1"), pos("B2"));
        assert_eq!(cycle_within(range, pos("A1"), Direction::Down), pos("A2"));
        assert_eq!(cycle_within(range, pos("A2"), Direction::Down), pos("B1"));
        assert_eq!(cycle_within(range, pos("B2"), Direction::Down), pos("A1"));
        assert_eq!(cycle_within(range, pos("B1"), Direction::Right), pos("A2"));
    }

    #[test]
    fn caret_moves_by_whole_characters() {
        let text = "añb";
        assert_eq!(next_boundary(text, 1), 3);
        assert_eq!(prev_boundary(text, 3), 1);
        assert_eq!(prev_boundary(text, 0), 0);
        assert_eq!(next_boundary(text, text.len()), text.len());
    }

    fn rows(first: u32, last: u32) -> Vec<RowIdx> {
        (first..=last)
            .map(|row| RowIdx::clamped(i64::from(row)))
            .collect()
    }

    fn cols(first: u16, last: u16) -> Vec<ColIdx> {
        (first..=last)
            .map(|col| ColIdx::clamped(i64::from(col)))
            .collect()
    }

    #[test]
    fn cache_covers_the_shown_rows_and_columns() {
        let ranges = cached_ranges(&rows(60, 180), &cols(2, 12), 0, 0);
        assert_eq!(ranges, vec![Range::new(pos("C61"), pos("M181"))]);
    }

    #[test]
    fn cache_skips_a_huge_hidden_span() {
        let mut shown = rows(0, 1);
        shown.extend(rows(1_000_001, 1_000_040));
        let ranges = cached_ranges(&shown, &cols(0, 9), 0, 0);
        assert_eq!(
            ranges,
            vec![
                Range::new(pos("A1"), pos("J2")),
                Range::new(pos("A1000002"), pos("J1000041")),
            ]
        );
        let cells: u32 = ranges
            .iter()
            .map(|r| {
                (r.end.row.get() - r.start.row.get() + 1)
                    * (u32::from(r.end.col.get() - r.start.col.get()) + 1)
            })
            .sum();
        assert!(cells < 1_000);
    }

    #[test]
    fn cache_reads_no_hidden_row_between_shown_ones() {
        let filtered: Vec<RowIdx> = (0..40)
            .map(|row| RowIdx::clamped(i64::from(row) * 20))
            .collect();
        let ranges = cached_ranges(&filtered, &cols(0, 5), 0, 0);
        assert_eq!(ranges.len(), 40);
        let rows_read: u32 = ranges
            .iter()
            .map(|r| r.end.row.get() - r.start.row.get() + 1)
            .sum();
        assert_eq!(rows_read, 40);
        assert_eq!(ranges[1], Range::new(pos("A21"), pos("F21")));
    }

    #[test]
    fn cache_keeps_the_frozen_panes() {
        let ranges = cached_ranges(&rows(60, 180), &cols(2, 12), 2, 2);
        assert_eq!(ranges.len(), 4);
        assert!(ranges.contains(&Range::new(pos("C1"), pos("M2"))));
        assert!(ranges.contains(&Range::new(pos("A61"), pos("B181"))));
        assert!(ranges.contains(&Range::new(pos("A1"), pos("B2"))));
    }

    #[test]
    fn frozen_panes_are_capped_to_what_fits_on_screen() {
        assert_eq!(capped_frozen(2, 3), (2, 3));
        assert_eq!(
            capped_frozen(1_048_575, 16_383),
            (MAX_FROZEN_ROWS, MAX_FROZEN_COLS)
        );
    }

    #[test]
    fn typed_text_replaces_the_value_and_keeps_the_style() {
        let mut existing = GridCell {
            text: "Cliente 2301".into(),
            kind: ValueKind::Text,
            style: CellStyle::default(),
            number_as_text: false,
        };
        existing.style.bold = true;
        let preview = typed_preview(Some(&existing), &"a".into()).unwrap();
        assert_eq!(preview.text.as_ref(), "a");
        assert_eq!(preview.kind, ValueKind::Text);
        assert!(preview.style.bold);
        assert_eq!(
            typed_preview(None, &"12.5".into()).unwrap().kind,
            ValueKind::Number
        );
        assert_eq!(
            typed_preview(None, &"".into()).unwrap().kind,
            ValueKind::Empty
        );
    }

    #[test]
    fn only_finite_numbers_preview_as_numbers() {
        for text in ["inf", "-inf", "nan", "infinity", "NaN"] {
            assert_eq!(
                typed_preview(None, &text.into()).unwrap().kind,
                ValueKind::Text,
                "{text}"
            );
        }
        assert_eq!(
            typed_preview(None, &"-1e3".into()).unwrap().kind,
            ValueKind::Number
        );
    }

    #[test]
    fn a_typed_formula_keeps_the_last_value() {
        assert!(typed_preview(None, &"=A1+1".into()).is_none());
    }

    #[test]
    fn painter_badge_places_and_flips_per_axis_for_armed_and_locked() {
        let size = (400.0, 300.0);
        assert_eq!(
            painter_badge_origin(PainterMode::Off, (100.0, 100.0), size, false),
            None
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (100.0, 100.0), size, true),
            None
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (390.0, 100.0), size, false),
            None
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (100.0, 290.0), size, false),
            None
        );

        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (100.0, 100.0), size, false),
            Some((109.0, 109.0))
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (369.0, 100.0), size, false),
            Some((378.0, 109.0))
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (370.0, 100.0), size, false),
            Some((339.0, 109.0))
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Armed, (100.0, 270.0), size, false),
            Some((109.0, 239.0))
        );

        assert_eq!(
            painter_badge_origin(PainterMode::Locked, (363.0, 100.0), size, false),
            Some((372.0, 109.0))
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Locked, (364.0, 100.0), size, false),
            Some((333.0, 109.0))
        );
        assert_eq!(
            painter_badge_origin(PainterMode::Locked, (100.0, 264.0), size, false),
            Some((109.0, 233.0))
        );
    }

    #[test]
    fn active_description_combines_formula_and_note() {
        let empty = gpui_kit::SharedString::default();
        let formula: gpui_kit::SharedString = "=SUM(A1:A5)+SUM(B1:B5)+1".to_string().into();
        let note: gpui_kit::SharedString = "Note: Check the total of the month".to_string().into();
        assert_eq!(active_description(&empty, &empty).as_ref(), "");
        let formula_only = active_description(&formula, &empty);
        assert_eq!(formula_only.as_ref(), "=SUM(A1:A5)+SUM(B1:B5)+1");
        assert_eq!(formula_only.as_ptr(), formula.as_ptr());
        let note_only = active_description(&empty, &note);
        assert_eq!(note_only.as_ref(), "Note: Check the total of the month");
        assert_eq!(note_only.as_ptr(), note.as_ptr());
        let sum: gpui_kit::SharedString = "=SUM(A1:A5)".into();
        let authored: gpui_kit::SharedString = "Note by Marta: Check total".into();
        assert_eq!(
            active_description(&sum, &authored).as_ref(),
            "=SUM(A1:A5), Note by Marta: Check total"
        );
    }
}
