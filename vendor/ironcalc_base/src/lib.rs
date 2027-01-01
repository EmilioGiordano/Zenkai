//! # IronCalcBase engine API
//!
//! This is the documentation for the base engine API.
//!
//! # Basic usage
//!
//! Add the dependency in Cargo.toml:
//!
//! ```toml
//! [dependencies]
//! ironcalc_base = { git = "https://github.com/ironcalc/IronCalc" }
//! ```
//!
//! <small> until version 1.0.0 you should use the git dependencies as stated </small>
//!
//! In this example we use the excel function `CONCAT` to concatenate strings in cells `A1` and `B1`:
//!
//! ```rust
#![doc = include_str!("../examples/hello_world.rs")]
//! ```
//!
//! In this example, we demonstrate our ability to handle formulas and errors:
//!
//! ```rust
#![doc = include_str!("../examples/formulas_and_errors.rs")]
//! ```

#![warn(clippy::print_stdout)]

pub mod auto_filter;
pub mod builtin_styles;
pub mod calc_result;
pub mod cell;
pub mod cell_store;
pub mod cf_types;
pub mod colors;
pub mod data_table;
pub mod expressions;
pub mod formatter;
pub mod language;
mod kept_bytes;
mod line_edit;
mod line_entries;
mod line_plan;
pub mod locale;
pub mod new_empty;
pub mod number_format;
pub mod themes;
pub mod types;
pub mod worksheet;

pub use crate::constants::COLUMN_WIDTH_FACTOR;
pub use crate::constants::LAST_COLUMN;
pub use crate::constants::MAX_ROW_HEIGHT;
pub use crate::constants::ROW_HEIGHT_FACTOR;

mod actions;
mod arithmetic;
mod array_cells;
mod array_room;
mod cast;
mod cell_areas;
mod cell_hash;
mod cf_index;
mod cf_parts;
mod cf_results;
mod cf_room;
mod cf_runs;
mod circles;
mod conditional_formatting;
mod constants;
mod criteria_ranges;
mod criteria_totals;
mod cut_paste;
mod cut_rules;
mod dependency_index;
mod exact_sum;
mod formula_runs;
mod formula_styles;
mod functions;
mod implicit_intersection;
mod incremental;
mod lambda_use;
mod lookup_indexes;
mod model;
mod name_cuts;
mod name_dependencies;
mod name_formulas;
mod name_rename;
mod name_use;
pub mod open_budget;
mod ordered_ranges;
mod range_cells;
mod range_totals;
mod reference_operand;
mod sheet_references;
mod sorted_formulas;
mod spill_reads;
mod spill_writes;
mod stack_room;
mod styles;
mod table_names;
mod text_limit;
mod trace;
mod tz;
mod units;
mod unknown_functions;
mod user_model;
mod utils;
mod workbook;

#[cfg(test)]
mod test;

#[cfg(any(test, feature = "mock_time"))]
pub mod mock_time;

pub use functions::{implemented_function_names, Function};
pub use incremental::Recalculation;
pub use line_edit::{
    ends_over_several_sheets, with_sheet_lost, with_sheet_renamed, with_sheets_renamed,
    with_sheets_renamed_among, ColumnRenames, LostColumns, RowInsert, SheetTaken,
};
pub use locale::get_supported_locales;
pub use model::get_milliseconds_since_epoch;
pub use model::FmtSettings;
pub use model::Model;
pub use stack_room::{tell_stack_size, with_large_stack};
pub use trace::Dependents;
pub use unknown_functions::{
    has_parse_error, may_keep_stored_value, reads_a_link, reads_a_name_over_names, LeftToExcel,
};
pub use user_model::BorderArea;
pub use user_model::ClipboardData;
pub use user_model::MovedLines;
pub use user_model::PaintFormatError;
pub use user_model::RemoveDuplicatesError;
pub use user_model::RemovedRows;
pub use user_model::StepCells;
pub use user_model::UserModel;
pub use utils::get_all_timezones;
