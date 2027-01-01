#![forbid(unsafe_code)]

#[cfg(test)]
mod add_notes_loss_tests;
#[cfg(test)]
mod add_notes_tests;
mod alignment;
mod auto_filter;
mod blank_formats;
mod blank_stretch;
mod carried_moves;
mod cell_entry;
mod cell_moves;
#[cfg(test)]
mod cell_notes_tests;
mod circular_errors;
mod column_units;
#[cfg(test)]
mod comment_threads_tests;
mod conditional_format;
#[cfg(test)]
mod content_cells_property;
mod copy;
#[cfg(test)]
mod copy_tests;
mod data_table_formula;
mod data_validations;
mod date_names;
mod date_system;
mod date_time_text;
mod day_first_date;
#[cfg(test)]
mod delete_notes_tests;
#[cfg(test)]
mod deleted_table_columns_tests;
mod duplicates;
#[cfg(test)]
mod edit_notes_tests;
mod edit_profile;
mod error;
mod excel_request;
mod extended_rules;
mod external_links;
mod file;
mod fill;
mod fill_formats;
mod fill_moments;
#[cfg(test)]
mod filled_blocks_property;
#[cfg(test)]
mod filled_table_columns_tests;
mod filter_criteria;
mod filtered_clear;
pub mod find;
mod fingerprint;
mod fonts;
mod goal_seek;
mod held;
mod hibernation;
mod ignored_errors;
mod inputs_plan;
#[cfg(test)]
mod inserted_table_columns_tests;
mod kept_beside;
mod line_styles;
mod model;
#[cfg(test)]
mod name_attributes_tests;
#[cfg(test)]
mod name_fill_tests;
#[cfg(test)]
mod name_recalculation_tests;
mod new_columns;
mod new_notes;
mod note_drawing;
#[cfg(test)]
mod notes_test_fixture;
mod number_text;
mod old_parts;
#[cfg(test)]
mod paint_format_tests;
mod paste_block;
#[cfg(test)]
mod paste_conditional_format_tests;
mod paste_operation;
#[cfg(test)]
mod paste_operation_tests;
mod paste_special;
#[cfg(test)]
mod paste_special_tests;
mod per_string;
mod preflight;
#[cfg(test)]
mod ragged_inputs;
mod range_set;
mod rectangles;
mod replaced_errors;
mod row_moves;
mod row_split;
mod save;
mod save_parts;
mod save_patch;
mod save_rows;
mod save_sheet;
mod saved;
mod series;
mod series_fill;
mod shared_copies;
#[cfg(test)]
mod shared_copies_property;
mod sheet_copy;
mod sheet_elements;
mod sheet_notes;
mod sheet_settings;
mod sheet_zoom;
mod shown_cells;
mod sort_header;
mod sort_key;
#[cfg(test)]
mod sort_properties;
mod sort_range;
#[cfg(test)]
mod spare_room_tests;
mod stale_temps;
mod stored_rows;
mod streamed_write;
mod style_growth;
#[cfg(test)]
mod subtotal_tables_tests;
mod table_cells;
mod table_columns;
mod table_fill;
mod table_formula;
mod table_formula_scan;
mod table_header_names;
mod table_headers;
mod table_links;
mod table_range;
mod table_references;
mod table_shift;
#[cfg(test)]
mod table_shift_property;
#[cfg(test)]
mod table_shift_tests;
mod table_xml;
mod table_xml_edit;
mod text_convert;
mod text_inputs;
mod text_losses;
mod text_numbers;
mod text_preview;
mod text_runs;
mod text_source;
mod text_split;
mod text_to_columns;
mod text_write;
mod theme_slots;
mod trace;
mod typed_digits;
mod typed_entry;
mod typed_time;
mod undo_limit;
mod unused_texts;
#[cfg(test)]
mod used_end_property;
mod watch;
mod whole_tables;
mod workbook;
mod xlsx_read;
mod yearless_date;

pub use cell_entry::CellEntry;
pub use cell_moves::{Follower, Unfollowed};
pub use conditional_format::{
    ClearedRules, HighlightRule, MAX_DUPLICATE_PREVIEW_CELLS, MAX_PREVIEW_CELLS, MAX_VALUE_CHARS,
    OtherRule, Preset, Repeats, RuleAdded, RulePreview, ValueField, ValueProblem, ValueRefused,
};
pub use date_system::DateSystem;
pub use duplicates::{HeaderRow, RemovedRows};
pub use edit_profile::{EditProfile, RecalcMode};
pub use error::EngineError;
pub use file::{
    Opened, Unsupported, open_xlsx, open_xlsx_cancellable, open_xlsx_with, scan_unsupported,
    write_atomic,
};
pub use fill::{FillDirection, FillMode, FillOutlook, FilledDown};
pub use goal_seek::{GoalCell, GoalSeek, GoalSeekEnd, MAX_ITERATIONS, TOLERANCE};
pub use hibernation::{Kept, MAX_DUMP_BYTES};
pub use ironcalc::base::implemented_function_names as function_names;
pub use ironcalc::base::with_large_stack;
pub use model::FormatEdits;
pub use number_text::{ENGLISH, SPANISH, Separators};
pub use paste_block::past_part;
pub use paste_operation::{Loss, MathPaste, MathPasted, NAMED_CELLS, Operand, Operation};
pub use paste_special::{Blanks, Orientation, PasteContent};
pub use preflight::run_with_engine_stack;
pub use save::{SaveSnapshot, SaveTarget, save_xlsx, write_xlsx_unverified};
pub use saved::Stamp;
pub use series::{DateUnit, SeriesIn, SeriesRefusal, SeriesRequest, SeriesType};
pub use series_fill::{SeriesPlan, SeriesReach};
pub use shown_cells::{FileCell, FileCells, ShownCells};
pub use sort_range::MAX_SORT_CELLS;
pub use stored_rows::StoredRows;
pub use streamed_write::write_atomic_streaming;
pub use text_convert::{
    ColumnFormat, Converted, ImportDateOrder, MarksError, NumberMarks, TrailingMinus, convert,
};
pub use text_losses::general_changes;
pub use text_preview::PreviewRow;
pub use text_split::{Breaks, Consecutive, Delimiter, Qualifier, Spaces, Split};
pub use text_to_columns::{SplitDone, SplitPlan, SplitRefusal, TextToColumns};
pub use trace::DirectDependents;
pub use typed_time::clock_text;
pub use workbook::{
    Copied, Engine, MAX_FILL_CELLS, NumberTextOutcome, NumberTextScan, SheetChangeCause, Workbook,
    format_preview, is_date_format, tiled_extent, tiled_range,
};
pub use xlsx_read::{
    ListedSheet, ReadBook, ReaderComparison, XlsxReader, compare_readers, read_xlsx_bytes,
    sheet_names_of,
};
pub use yearless_date::YearlessDates;
pub use zenkai_xlsx_reader::limits::FormulaTooBig;
