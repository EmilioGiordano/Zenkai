use std::path::PathBuf;

use zenkai_types::{CellPos, ColIdx, Range, SheetId};
use zenkai_xlsx_reader::limits::FormulaTooBig;

use crate::series::SeriesRefusal;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("the file is not a valid xlsx workbook: {0}")]
    InvalidFile(String),
    #[error("the file was refused because it could harm Zenkai: {0}")]
    Unsafe(String),
    #[error("{0}")]
    TooLarge(String),
    #[error("the saved copy could not be reopened, the original was left untouched: {0}")]
    VerifyFailed(String),
    #[error("{} changed on disk since it was opened or last saved; nothing was written over it", .0.display())]
    ChangedOnDisk(PathBuf),
    #[error("{} could not be copied from ({reason}); save again to write it whole", .path.display())]
    BaseUnusable { path: PathBuf, reason: String },
    // Says nothing about who changed what: an edit to the workbook is enough.
    #[error("the unchanged rows of a sheet could not be copied from {} ({reason}); save again to write that sheet whole", .path.display())]
    RowsNotCopied { path: PathBuf, reason: String },
    #[error("what {} keeps beside its cells could not follow the edits ({reason}); save again to write the whole file", .path.display())]
    SheetListNotCopied { path: PathBuf, reason: String },
    #[error(
        "a formula or a defined name uses link [{0}] to another workbook, which the saved file would not have, and Excel would refuse it; find [{0}] and correct it"
    )]
    UnlistedLink(usize),
    #[error(
        "the workbook has {listed} links to other workbooks, and a save that writes the whole file keeps {limit} at most; remove some of them in another program"
    )]
    TooManyLinks { listed: usize, limit: usize },
    #[error("sheet {} does not exist", .0.0)]
    UnknownSheet(SheetId),
    #[error("the style of {pos} cannot be read: {reason}")]
    UnreadableStyle { pos: CellPos, reason: String },
    #[error("the memory dump of a workbook is unusable: {0}")]
    BadDump(String),
    #[error("{0}")]
    Rejected(String),
    #[error("several rows cannot be pasted into a filtered range")]
    FilteredPaste,
    #[error("the operation was cancelled; nothing was written")]
    Cancelled,
    #[error("no column was chosen to compare")]
    NoKeyColumns,
    #[error("column {0} is not in the range")]
    KeyColumnOutside(ColIdx),
    #[error("cells {0} are merged; unmerge them or select a range without them")]
    MergedCells(Range),
    #[error("the array in {0} can only move whole")]
    ArrayInRange(Range),
    #[error("an array formula can only be written back over all its cells")]
    PartOfArray,
    #[error("part of an array cannot be changed")]
    ArrayCellsKept,
    #[error("TABLE only belongs to what-if data tables and cannot be entered in a formula")]
    DataTableFunction,
    #[error("the insert would push cells in use off the end of the sheet")]
    CellsPastEnd,
    #[error("the lines to insert would copy too many formatted cells; insert fewer at once")]
    InsertCopiesTooMuch,
    #[error(
        "Clear All here would give too many cells a format of their own; clear the filter or select fewer columns first"
    )]
    ClearKeepsTooMuch,
    #[error("a sheet name has 1 to 31 characters and none of \\ / ? * : [ ]")]
    BadSheetName,
    #[error("another sheet already has that name")]
    SheetNameTaken,
    #[error("a number format is limited to {max} characters", max = crate::workbook::MAX_FORMAT_CODE)]
    FormatCodeTooLong,
    #[error("the number format cannot be used: {0}")]
    BadFormatCode(String),
    #[error("a rule would have too many separate areas; select fewer")]
    TooManyRuleAreas,
    #[error(transparent)]
    FormulaTooBig(#[from] FormulaTooBig),
    #[error("the range has too many cells to remove duplicates from at once")]
    DuplicateKeysTooLarge,
    #[error("the painted format would extend past the edge of the sheet")]
    PastSheetEdge,
    #[error("this format pattern cannot be painted onto whole columns or the whole sheet")]
    PaintPatternNotSupported,
    #[error("the paint would change more cells than can be painted at once")]
    PaintTooManyCells,
    #[error("the fill would change more cells than can be filled at once")]
    FillTooManyCells,
    #[error("the style would change more cells than can be styled at once")]
    StyleTooManyCells,
    #[error("the range has more used cells than the 1,000,000 that can be sorted at once")]
    SortTooManyCells,
    #[error("the notes of the sheet cannot be moved with their cells, so its rows were not moved")]
    NotesCannotMove,
    #[error("the notes of this sheet could not be read, so nothing was deleted")]
    NotesUnreadable,
    #[error("the notes of this sheet are only shown and a save would not keep them")]
    NotesNotSaved,
    #[error("there is no editable note on this cell")]
    NoteGone,
    #[error("the form controls of this sheet leave no place for its first note")]
    NotesBesideControls,
    #[error("this cell already has a note")]
    NoteExists,
    #[error("the links of the sheet cannot be moved with their cells, so its rows were not moved")]
    LinksCannotMove,
    #[error("the link over {0} cannot be split, so the rows were not moved")]
    LinkWouldSplit(Range),
    #[error(transparent)]
    TextToColumns(#[from] crate::text_to_columns::SplitRefusal),
    #[error("the replacement cannot be written in this cell")]
    NotReplaced,
    #[error("the ignored errors would be in too many separate places; ignore fewer cells at once")]
    TooManyIgnoredErrors,
    #[error("{0}")]
    Series(SeriesRefusal),
}

impl EngineError {
    // A file that needs more memory than the budget allows is not a dangerous file.
    pub(crate) fn refused(reason: String) -> EngineError {
        if reason.starts_with(ironcalc::base::open_budget::BUDGET_REFUSAL_PREFIX) {
            EngineError::TooLarge(reason)
        } else {
            EngineError::Unsafe(reason)
        }
    }

    // IronCalc tells its refusals in words. Those a user can meet have a variant, which the app
    // shows in its language; `tests/refusals_of_the_model.rs` meets each one.
    pub(crate) fn of_model(message: String) -> EngineError {
        const OF_AN_ARRAY: [&str; 5] = [
            "is part of an array formula",
            "a data table without its input cells",
            "contains array formulas",
            "holds part of an array",
            "would break an array formula",
        ];
        let ends = |end: &str| message.ends_with(end);
        if OF_AN_ARRAY.into_iter().any(ends) {
            EngineError::ArrayCellsKept
        } else if message.starts_with("Cannot shift cells because that would delete cells") {
            EngineError::CellsPastEnd
        } else if ends("because of the formatted cells beside them") {
            EngineError::InsertCopiesTooMuch
        } else if message.starts_with("Invalid name for a sheet: ") {
            EngineError::BadSheetName
        } else if message.starts_with("Sheet already exists: ") {
            EngineError::SheetNameTaken
        } else {
            EngineError::Rejected(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use ironcalc::base::open_budget::BUDGET_REFUSAL_PREFIX;

    use super::*;

    #[test]
    fn a_file_over_the_memory_budget_is_too_large_not_unsafe() {
        let error = EngineError::refused(format!("{BUDGET_REFUSAL_PREFIX}12.3 GB to open"));
        assert!(matches!(error, EngineError::TooLarge(_)));
        assert!(!error.to_string().contains("harm"), "{error}");
    }

    #[test]
    fn any_other_refusal_stays_unsafe() {
        let error = EngineError::refused("a formula is nested 300 levels deep".to_string());
        assert!(matches!(error, EngineError::Unsafe(_)));
    }
}
