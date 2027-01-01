#![forbid(unsafe_code)]

mod actions;
mod autocomplete;
mod cell_cache;
mod center_runs;
mod editor_lines;
mod extra_areas;
mod fill_handle;
mod filter_button;
mod formula_refs;
mod general;
mod grid;
mod header_select;
mod layout;
mod paint;
mod paint_failure;
mod range_union;
mod rotated_cache;
mod rotated_text;
mod scrollbar;
mod suggestion_placement;
mod svg_text;

pub use actions::*;
pub use autocomplete::function_names as autocomplete_function_names;
pub use cell_cache::merge as merge_cached_cells;
pub use center_runs::{CenterRun, RunCell, RunsWindow, StartedRun, window_runs};
pub use fill_handle::{FillFeedback, FillGesture};
pub use filter_button::FilterBar;
pub use grid::{
    Direction, EditMode, Editor, Entry, EntryCheck, Grid, GridCell, GridEvent, Hidden, LineResize,
    MAX_TYPED_PREVIEW_CELLS, MenuTarget, PainterMode, Selection, SheetView, SizeTip, ViewState,
    cached_ranges, step, typed_preview,
};
pub use header_select::{spans_all_columns, spans_all_rows};
pub use layout::Layout;
pub use paint::{
    Colors, HighContrast, NoteColors, PENDING_COLOR, filter_blue, frozen_divider, hover_face,
    selection_accent,
};
