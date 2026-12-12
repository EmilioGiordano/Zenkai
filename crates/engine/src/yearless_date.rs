// A day and month entered without a year, which Excel reads as that day of the current year.

use zenkai_types::{CellPos, Language, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::rectangles::covering_rectangles;
use crate::text_convert::TargetFormat;
use crate::text_numbers::CalendarDate;
use crate::text_write::TargetFormats;
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};

// Excel's built-in format 16, which it gives a day and month typed into a General cell.
pub(crate) const DAY_MONTH_FORMAT: &str = "d-mmm";

// The language gives the order of two numbers and the month names; the year comes from the
// caller's clock, read when the text is entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YearlessDates {
    pub language: Language,
    pub this_year: i32,
}

const ENGLISH_MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const SPANISH_MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

// Excel reads `1-2`, `1/2`, `2-Mar`, `Mar-2`, `Mar 2` and `MAR2` as a day of the current
// year; deliberate. Two numbers follow the locale's order, month first in English and day
// first in Spanish. Text as written only: no spaces around it, no `.` that could be a decimal.
pub(crate) fn read_yearless_date(text: &str, dates: YearlessDates) -> Option<CalendarDate> {
    let (day, month) = day_and_month(text, dates.language)?;
    CalendarDate::new(u32::try_from(dates.this_year).ok()?, month, day)
}

fn day_and_month(text: &str, language: Language) -> Option<(u32, u32)> {
    if let Some((first, second)) = text.split_once(['-', '/']) {
        return match (small_number(first), small_number(second)) {
            (Some(month), Some(day)) if language == Language::English => Some((day, month)),
            (Some(day), Some(month)) => Some((day, month)),
            _ => named(first, second, language),
        };
    }
    if let Some((first, second)) = text.split_once(' ') {
        return named(first, second, language);
    }
    let digits = text.find(|c: char| c.is_ascii_digit())?;
    let (name, day) = text.split_at(digits);
    Some((small_number(day)?, month_named(name, language)?))
}

// A day beside a month name, on either side.
fn named(first: &str, second: &str, language: Language) -> Option<(u32, u32)> {
    match (small_number(first), small_number(second)) {
        (Some(day), None) => Some((day, month_named(second, language)?)),
        (None, Some(day)) => Some((day, month_named(first, language)?)),
        _ => None,
    }
}

fn small_number(text: &str) -> Option<u32> {
    if !(1..=2).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

// The full name or its first three letters, in any case.
fn month_named(name: &str, language: Language) -> Option<u32> {
    if name.len() < 3 || !name.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let name = name.to_ascii_lowercase();
    let months = match language {
        Language::English => &ENGLISH_MONTHS,
        Language::Spanish => &SPANISH_MONTHS,
    };
    (1..)
        .zip(months)
        .find(|(_, month)| **month == name || (name.len() == 3 && month.starts_with(&name)))
        .map(|(number, _)| number)
}

impl Workbook {
    fn yearless_date(&self, text: &str, dates: YearlessDates) -> Option<CalendarDate> {
        read_yearless_date(text, dates).filter(|date| date.fits(self.date_system()))
    }

    // What typing `text` into a cell writes. A day and month is written as the date's ISO
    // text, which the engine reads in the workbook's date system, as `cell_input` decides
    // by the cell's format.
    pub fn enter_typed(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        dates: YearlessDates,
    ) -> Result<(), EngineError> {
        let Some(date) = self.yearless_date(text, dates) else {
            return self.set_input(sheet, pos, text);
        };
        match TargetFormat::of_code(&self.cell(sheet, pos).style.num_fmt) {
            TargetFormat::General => self.as_one_undo_step(|book| {
                book.without_counting(|book| {
                    book.set_number_format(sheet, Range::single(pos), DAY_MONTH_FORMAT)
                })?;
                book.set_input(sheet, pos, &date.iso())
            }),
            TargetFormat::Date => self.set_input(sheet, pos, &date.iso()),
            TargetFormat::Text | TargetFormat::Other => self.set_input(sheet, pos, text),
        }
    }

    // Ctrl+Enter: what typing `text` writes, in every cell of `range` by that cell's format,
    // as one undo step. Rows a filter hides are skipped, as `fill_with` skips them.
    pub fn fill_typed(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
        dates: YearlessDates,
    ) -> Result<(), EngineError> {
        let Some(date) = self.yearless_date(text, dates) else {
            return self.fill_with(sheet, from, text, range);
        };
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        let skipped = self.skipped_rows(sheet, range)?;
        let iso = date.iso();
        let mut day_months = Vec::new();
        let rows: Vec<Vec<String>> = {
            let ws = worksheet(self.model.get_model(), sheet)?;
            let targets = TargetFormats::of(self, ws, range);
            (0..i64::from(range.rows()))
                .map(|down| {
                    let row = range.start.row.offset(down);
                    (0..i64::from(range.cols()))
                        .map(|across| {
                            let pos = CellPos::new(row, range.start.col.offset(across));
                            match targets.at(ws, pos) {
                                TargetFormat::General => {
                                    if !skipped.contains(&row.get()) {
                                        day_months.push(pos);
                                    }
                                    iso.clone()
                                }
                                TargetFormat::Date => iso.clone(),
                                TargetFormat::Text | TargetFormat::Other => text.to_string(),
                            }
                        })
                        .collect()
                })
                .collect()
        };
        self.as_one_undo_step(|book| {
            book.without_counting(|book| {
                covering_rectangles(day_months)
                    .into_iter()
                    .try_for_each(|cells| book.set_number_format(sheet, cells, DAY_MONTH_FORMAT))
            })?;
            book.fill_rows(sheet, range, &rows, &skipped)
        })
    }
}

#[cfg(test)]
pub(crate) const ENGLISH_2026: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const SPANISH_2026: YearlessDates = YearlessDates {
        language: Language::Spanish,
        this_year: 2026,
    };

    fn read(text: &str, dates: YearlessDates) -> Option<String> {
        read_yearless_date(text, dates).map(CalendarDate::iso)
    }

    #[test]
    fn two_numbers_follow_the_order_of_the_language() {
        assert_eq!(read("1-2", ENGLISH_2026).as_deref(), Some("2026-01-02"));
        assert_eq!(read("01/02", ENGLISH_2026).as_deref(), Some("2026-01-02"));
        assert_eq!(read("1-2", SPANISH_2026).as_deref(), Some("2026-02-01"));
        assert_eq!(read("31/12", SPANISH_2026).as_deref(), Some("2026-12-31"));
        assert_eq!(read("31/12", ENGLISH_2026), None);
    }

    #[test]
    fn a_month_name_goes_on_either_side_of_the_day() {
        for text in [
            "2-Mar", "Mar-2", "mar/2", "Mar 2", "2 march", "MAR2", "March2",
        ] {
            assert_eq!(
                read(text, ENGLISH_2026).as_deref(),
                Some("2026-03-02"),
                "{text}"
            );
        }
        for text in ["2-abr", "ABR2", "2 abril", "abr/2"] {
            assert_eq!(
                read(text, SPANISH_2026).as_deref(),
                Some("2026-04-02"),
                "{text}"
            );
        }
        assert_eq!(read("2-Apr", SPANISH_2026), None);
        assert_eq!(read("2-abr", ENGLISH_2026), None);
    }

    #[test]
    fn anything_else_is_no_date() {
        for text in [
            "", "1", "13-13", "0-1", "1-2-3-4", "A1-2", "AB12", "1.2", "1,2", " 1-2", "1-2 ",
            "1 2", "1--2", "-1-2", "100-1", "1-100", "Ma1", "Marc1", "Mar", "2Mar", "Mar 2 ",
            "Mar  2", "Mar-2026", "2/30", "Mär1",
        ] {
            assert_eq!(read(text, ENGLISH_2026), None, "{text:?}");
            assert_eq!(read(text, SPANISH_2026), None, "{text:?}");
        }
    }

    #[test]
    fn february_29_needs_a_leap_year() {
        let leap = YearlessDates {
            this_year: 2028,
            ..ENGLISH_2026
        };
        assert_eq!(read("2/29", leap).as_deref(), Some("2028-02-29"));
        assert_eq!(read("2/29", ENGLISH_2026), None);
    }

    #[test]
    fn a_year_outside_the_calendar_gives_no_date() {
        for this_year in [-1, 0, 1899, 10_000] {
            let dates = YearlessDates {
                this_year,
                ..ENGLISH_2026
            };
            assert_eq!(read("1-2", dates), None, "{this_year}");
        }
    }

    proptest! {
        #[test]
        fn any_text_reads_without_panicking(text in any::<String>(), spanish in any::<bool>()) {
            let language = if spanish { Language::Spanish } else { Language::English };
            let dates = YearlessDates { language, this_year: 2026 };
            if let Some(date) = read_yearless_date(&text, dates) {
                prop_assert!(date.iso().starts_with("2026-"));
            }
        }
    }
}
