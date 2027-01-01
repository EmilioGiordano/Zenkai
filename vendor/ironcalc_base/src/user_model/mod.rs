#![deny(missing_docs)]

mod autofill;
mod border;
mod border_utils;
mod clipboard;
mod column_styles;
mod common;
mod conditional_formatting;
mod cut_lines;
mod fill_formula;
mod fill_style;
pub(crate) mod history;
mod named_cell_styles;
mod paint_format;
pub(crate) mod recalculation;
mod remove_duplicates;
mod repeat_formulas;
mod sequence_detector;
mod set_inputs;
mod ui;
mod undo_redo;

pub use common::UserModel;

#[cfg(test)]
pub use ui::SelectedView;

pub use clipboard::ClipboardData;
pub use common::BorderArea;
pub use history::{MovedLines, StepCells};
pub use paint_format::PaintFormatError;
pub use remove_duplicates::{RemoveDuplicatesError, RemovedRows};
