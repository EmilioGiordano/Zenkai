// A day and month entered without a year, which Excel reads as that day of the current year.

use zenkai_types::{CellPos, Language, SheetId};

use crate::error::EngineError;
use crate::workbook::{Engine, Workbook};

// The language gives the order of two numbers and the month names; the year comes from the
// caller's clock, read when the text is entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YearlessDates {
    pub language: Language,
    pub this_year: i32,
}

impl Workbook {
    // What typing `text` into a cell writes.
    pub fn enter_typed(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        dates: YearlessDates,
    ) -> Result<(), EngineError> {
        self.set_input(sheet, pos, text)
    }
}

#[cfg(test)]
pub(crate) const ENGLISH_2026: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};
