// What typing writes in a cell, by the cell's number format, and the text editing a cell starts
// from, so that typing it back changes nothing.

use std::collections::BTreeMap;

use ironcalc::base::formatter::format::format_number_with_date_system;
use ironcalc::base::formatter::lexer::{Lexer, Token};
use ironcalc::base::locale::get_default_locale;
use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, Language, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::date_system::DateSystem;
use crate::day_first_date::{DayFirst, read_day_first};
use crate::error::EngineError;
use crate::rectangles::covering_rectangles;
use crate::text_convert::TargetFormat;
use crate::text_write::TargetFormats;
use crate::typed_time::{is_negative_time, read_time};
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook, col_i32, row_i32};
use crate::yearless_date::{DAY_MONTH_FORMAT, YearlessDates, read_yearless_date};

// The input the engine is given in place of the typed text, and the number format the cell
// takes first so that the engine keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CellWrite {
    pub(crate) input: String,
    pub(crate) format: Option<String>,
}

impl CellWrite {
    pub(crate) fn keeping_format(input: String) -> CellWrite {
        CellWrite {
            input,
            format: None,
        }
    }
}

// `None` where the engine reads the text as typed. A date is written as its ISO text, which the
// engine reads in the workbook's date system and alike in every language.
pub(crate) fn typed_write(
    text: &str,
    dates: YearlessDates,
    days: DateSystem,
    target: TargetFormat,
) -> Option<CellWrite> {
    if target == TargetFormat::Text {
        return None;
    }
    if target == TargetFormat::Fraction
        && let Some(value) = read_fraction(text)
    {
        return Some(CellWrite::keeping_format(value));
    }
    if let Some(time) = read_time(text, dates, days) {
        return Some(CellWrite {
            input: exact_input(time.value),
            format: time.format.filter(|_| target == TargetFormat::General),
        });
    }
    if is_negative_time(text, dates.language) {
        return Some(CellWrite::keeping_format(format!("'{text}")));
    }
    // Excel reads a day and month as a date only in a General or date cell.
    if let Some(date) = read_yearless_date(text, dates).filter(|date| date.fits(days)) {
        return match target {
            TargetFormat::General => Some(CellWrite {
                input: date.iso(),
                format: Some(DAY_MONTH_FORMAT.to_string()),
            }),
            TargetFormat::Date => Some(CellWrite::keeping_format(date.iso())),
            _ => None,
        };
    }
    if dates.language == Language::English {
        return None;
    }
    match read_day_first(text, days)? {
        DayFirst::Date { date, .. } if target == TargetFormat::Date => {
            Some(CellWrite::keeping_format(date.iso()))
        }
        DayFirst::Date { date, code } => Some(CellWrite {
            input: date.iso(),
            format: Some(code),
        }),
        // Excel es-ES keeps `1/13/2026` as text; the apostrophe stops the engine reading it
        // month first.
        DayFirst::Text => Some(CellWrite::keeping_format(format!("'{text}"))),
    }
}

// The shortest text that reads back as the same number, so nothing of a time is lost.
pub(crate) fn exact_input(value: f64) -> String {
    value.to_string()
}

// Excel reads `1/2`, `3 1/4` or `-1/2` typed into a cell with a fraction format as its value.
// Each number has at most 15 digits, which a double holds exactly.
fn read_fraction(text: &str) -> Option<String> {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = match rest.split_once(' ') {
        Some((whole, fraction)) => (digits(whole)?, fraction),
        None => (0.0, rest),
    };
    let (numerator, denominator) = fraction.split_once('/')?;
    let (numerator, denominator) = (digits(numerator)?, digits(denominator)?);
    if denominator == 0.0 {
        return None;
    }
    let value = whole + numerator / denominator;
    Some(if negative && value != 0.0 {
        (-value).to_string()
    } else {
        value.to_string()
    })
}

fn digits(text: &str) -> Option<f64> {
    if !(1..=15).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

// The short date of `language`, which typing reads back as the same day.
pub(crate) fn short_date_code(language: Language) -> &'static str {
    match language {
        Language::English => "m/d/yyyy",
        Language::Spanish => "d/m/yyyy",
    }
}

pub(crate) fn shown_as(value: f64, code: &str, days: DateSystem) -> Option<String> {
    let shown = format_number_with_date_system(value, code, get_default_locale(), days.into());
    shown.error.is_none().then_some(shown.text)
}

// A date format with no time in it, read as the engine reads a date format.
fn is_date_only(code: &str) -> bool {
    let mut lexer = Lexer::new(code);
    let mut date = false;
    loop {
        match lexer.next_token() {
            Token::EOF => return date,
            Token::Hour
            | Token::HourPadded
            | Token::Second
            | Token::SecondPadded
            | Token::ElapsedHour
            | Token::ElapsedHourPadded
            | Token::ElapsedMinute
            | Token::ElapsedMinutePadded
            | Token::ElapsedSecond
            | Token::ElapsedSecondPadded
            | Token::AMPM => return false,
            token => date |= token.is_date(),
        }
    }
}

impl Workbook {
    // What typing `text` into a cell writes, by the cell's format.
    pub fn enter_typed(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        dates: YearlessDates,
    ) -> Result<(), EngineError> {
        if let Some(input) = self.typed_back(sheet, pos, text, dates.language) {
            return self.set_input(sheet, pos, &input);
        }
        let target = TargetFormat::of_code(&self.cell(sheet, pos).style.num_fmt);
        if let Some(cut) = self.cut_typed_digits(text, target) {
            return self.set_input(sheet, pos, &cut);
        }
        match typed_write(text, dates, self.date_system(), target) {
            None => self.set_input(sheet, pos, text),
            Some(CellWrite {
                input,
                format: None,
            }) => self.set_input(sheet, pos, &input),
            Some(CellWrite {
                input,
                format: Some(code),
            }) => self.as_one_undo_step(|book| {
                book.without_counting(|book| {
                    book.set_number_format(sheet, Range::single(pos), &code)
                })?;
                book.set_input(sheet, pos, &input)
            }),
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
        let days = self.date_system();
        let cut = self.cut_typed_digits(text, TargetFormat::General);
        if let Some(cut) = cut.as_deref().filter(|_| self.is_formula(text)) {
            return self.fill_cut_formula(sheet, from, (text, cut), range);
        }
        let write_in = |target| {
            cut.clone()
                .map(CellWrite::keeping_format)
                .or_else(|| typed_write(text, dates, days, target))
        };
        let general = write_in(TargetFormat::General);
        let date = write_in(TargetFormat::Date);
        let fraction = write_in(TargetFormat::Fraction);
        let other = write_in(TargetFormat::Other);
        let back = self.typed_back(sheet, from, text, dates.language);
        let as_typed = [&general, &date, &fraction, &other]
            .iter()
            .all(|write| write.is_none());
        if as_typed && back.is_none() {
            return self.fill_with(sheet, from, text, range);
        }
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        let skipped = self.skipped_rows(sheet, range)?;
        let mut formatted: BTreeMap<&str, Vec<CellPos>> = BTreeMap::new();
        let rows: Vec<Vec<String>> = {
            let ws = worksheet(self.model.get_model(), sheet)?;
            let targets = TargetFormats::of(self, ws, range);
            (0..i64::from(range.rows()))
                .map(|down| {
                    let row = range.start.row.offset(down);
                    (0..i64::from(range.cols()))
                        .map(|across| {
                            let pos = CellPos::new(row, range.start.col.offset(across));
                            if let Some(input) = back.as_ref().filter(|_| pos == from) {
                                return input.clone();
                            }
                            let write = match targets.at(ws, pos) {
                                TargetFormat::General => general.as_ref(),
                                TargetFormat::Date => date.as_ref(),
                                TargetFormat::Fraction => fraction.as_ref(),
                                TargetFormat::Other => other.as_ref(),
                                TargetFormat::Text => None,
                            };
                            let Some(CellWrite { input, format }) = write else {
                                return text.to_string();
                            };
                            if let Some(code) = format
                                && !skipped.contains(&row.get())
                            {
                                formatted.entry(code.as_str()).or_default().push(pos);
                            }
                            input.clone()
                        })
                        .collect()
                })
                .collect()
        };
        self.as_one_undo_step(|book| {
            book.without_counting(|book| {
                formatted.into_iter().try_for_each(|(code, cells)| {
                    covering_rectangles(cells)
                        .into_iter()
                        .try_for_each(|cells| book.set_number_format(sheet, cells, code))
                })
            })?;
            book.fill_rows(sheet, range, &rows, &skipped)
        })
    }

    // The cut formula is extended from cell to cell; a cell formatted as text takes the text as
    // typed, with all its digits.
    fn fill_cut_formula(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        (typed, cut): (&str, &str),
        range: Range,
    ) -> Result<(), EngineError> {
        let mut rows = self.extended_inputs(sheet, from, cut, range)?;
        let ws = worksheet(self.model.get_model(), sheet)?;
        let targets = TargetFormats::of(self, ws, range);
        for (down, row) in (0..).zip(&mut rows) {
            for (across, input) in (0..).zip(row) {
                let pos =
                    CellPos::new(range.start.row.offset(down), range.start.col.offset(across));
                if targets.at(ws, pos) == TargetFormat::Text {
                    *input = typed.to_string();
                }
            }
        }
        let skipped = self.skipped_rows(sheet, range)?;
        self.fill_rows(sheet, range, &rows, &skipped)
    }

    // The text editing a cell starts from. A number with a date-only format is the short date
    // of `language`, which typing reads back as the same day, as in Excel's edit bar; anything
    // else is the cell's input.
    pub fn edit_text(&self, sheet: SheetId, pos: CellPos, language: Language) -> String {
        self.short_date(sheet, pos, language)
            .unwrap_or_else(|| self.input(sheet, pos))
    }

    // The input that leaves a date or a time as it is when `text` is the one editing it starts
    // from, which can leave out its day or its seconds, or name the day before the month.
    fn typed_back(
        &self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        language: Language,
    ) -> Option<String> {
        let (value, code) = self.number_and_format(sheet, pos)?;
        let same = TargetFormat::of_code(&code) == TargetFormat::Date
            && self.edit_text(sheet, pos, language) == text;
        same.then(|| exact_input(value))
    }

    fn short_date(&self, sheet: SheetId, pos: CellPos, language: Language) -> Option<String> {
        let (value, code) = self.number_and_format(sheet, pos)?;
        // Serial 0 shows as Excel's 1/0/1900, which reads back as text.
        if value < 1.0 || !is_date_only(&code) {
            return None;
        }
        shown_as(value, short_date_code(language), self.date_system())
    }

    // `None` for anything but a number, and for one in a cell with an apostrophe.
    fn number_and_format(&self, sheet: SheetId, pos: CellPos) -> Option<(f64, String)> {
        let model = self.model.get_model();
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let ws = model.workbook.worksheet(sheet.0).ok()?;
        let Some(Cell::NumberCell { v, .. }) = ws.cell(row, col) else {
            return None;
        };
        let style = model.get_style_for_cell(sheet.0, row, col).ok()?;
        (!style.quote_prefix).then_some((*v, style.num_fmt))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_fraction_reads_as_its_value() {
        assert_eq!(read_fraction("1/2").as_deref(), Some("0.5"));
        assert_eq!(read_fraction("3 1/4").as_deref(), Some("3.25"));
        assert_eq!(read_fraction("-1/2").as_deref(), Some("-0.5"));
        assert_eq!(read_fraction("3/2").as_deref(), Some("1.5"));
        assert_eq!(read_fraction("-0/2").as_deref(), Some("0"));
        assert_eq!(
            read_fraction("1/3").map(|text| text.parse::<f64>().unwrap()),
            Some(1.0 / 3.0)
        );
    }

    #[test]
    fn anything_else_is_no_fraction() {
        for text in [
            "",
            "1",
            "1/0",
            "1/",
            "/2",
            "1 /2",
            "1/ 2",
            "1  1/2",
            " 1/2",
            "1/2 ",
            "+1/2",
            "1.5/2",
            "1/2/3",
            "a/b",
            "1 2",
            "--1/2",
            "1234567890123456/2",
        ] {
            assert_eq!(read_fraction(text), None, "{text:?}");
        }
    }

    #[test]
    fn only_a_date_format_without_time_is_date_only() {
        for code in [
            "d-mmm",
            "dd/mm/yyyy",
            "m/d/yyyy",
            "mmm-yy",
            "dddd",
            "yyyy-mm-dd",
        ] {
            assert!(is_date_only(code), "{code}");
        }
        for code in [
            "general",
            "0.00",
            "@",
            "h:mm",
            "d/m/yyyy h:mm",
            "mm:ss",
            "[h]:mm",
            "m/d/yy h:mm AM/PM",
        ] {
            assert!(!is_date_only(code), "{code}");
        }
    }

    proptest! {
        #[test]
        fn any_text_reads_as_a_fraction_without_panicking(text in any::<String>()) {
            if let Some(value) = read_fraction(&text) {
                prop_assert!(value.parse::<f64>().is_ok_and(f64::is_finite));
            }
        }
    }
}
