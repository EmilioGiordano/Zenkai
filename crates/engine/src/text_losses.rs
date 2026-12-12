// Text to Columns, warning: what General, and Date where it does not fit, would change in the
// pieces, counted before Finish.

use std::sync::atomic::AtomicBool;

use crate::date_system::DateSystem;
use crate::error::EngineError;
use crate::text_convert::{
    ColumnFormat, Converted, NumberMarks, convert_within, general, kept_text,
};
use crate::text_numbers::{CalendarDate, read_number, read_typed_date};
use crate::text_source::{SourceRows, unless_cancelled};
use crate::text_to_columns::TextToColumns;
use crate::workbook::Workbook;
use crate::yearless_date::YearlessDates;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Losses {
    pub(crate) zeros: u64,
    pub(crate) digits: u64,
    pub(crate) changed: u64,
    pub(crate) dates: u64,
    // The dates that are a day and month, which take d-mmm; full dates keep their text.
    pub(crate) day_months: u64,
    pub(crate) unparsed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DateShape {
    DayMonth,
    Full,
}

impl Losses {
    fn count(&mut self, piece: &str, format: ColumnFormat, job: &TextToColumns, days: DateSystem) {
        let spaces = job.split.spaces();
        let text = kept_text(piece, format, spaces);
        match format {
            ColumnFormat::General => {
                self.zeros += u64::from(leading_zero_loss(text, job.marks));
                self.digits += u64::from(many_digits(text, job.marks));
                self.changed += u64::from(general_number_reworded(text, job.marks));
                let shape = general_date(text, job.marks, job.dates)
                    .filter(|(date, _)| date.fits(days))
                    .map(|(_, shape)| shape);
                self.dates += u64::from(shape.is_some());
                self.day_months += u64::from(shape == Some(DateShape::DayMonth));
            }
            ColumnFormat::Date(_) => {
                let converted = convert_within(piece, format, job.marks, job.dates, spaces, days);
                self.unparsed += u64::from(matches!(converted, Some(Converted::Text(_))));
            }
            ColumnFormat::Text | ColumnFormat::Skip => {}
        }
    }
}

impl Workbook {
    pub(crate) fn losses(
        &self,
        job: &TextToColumns,
        rows: &SourceRows,
        kept: &[usize],
        cancel: &AtomicBool,
    ) -> Result<Losses, EngineError> {
        let mut losses = Losses::default();
        for row in &rows.rows {
            unless_cancelled(cancel)?;
            for piece in kept {
                let text = row.pieces.get(*piece).map_or("", String::as_str);
                losses.count(text, job.format(*piece), job, self.date_system());
            }
        }
        Ok(losses)
    }
}

pub fn general_changes(piece: &str, marks: NumberMarks, dates: YearlessDates) -> bool {
    leading_zero_loss(piece, marks)
        || many_digits(piece, marks)
        || general_number_reworded(piece, marks)
        || general_date(piece, marks, dates).is_some()
}

fn leading_zero_loss(piece: &str, marks: NumberMarks) -> bool {
    if read_number(piece, marks).is_none() {
        return false;
    }
    let text = piece.trim_matches([' ', '\u{a0}']);
    let rest = text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    let rest = rest.trim_start();
    let rest = rest
        .strip_prefix(['$', '€'])
        .map(|body| body.trim_start())
        .unwrap_or(rest);
    let mut chars = rest.chars();
    match chars.next() {
        Some('0') => matches!(chars.next(), Some(next) if next.is_ascii_digit()),
        _ => false,
    }
}

fn many_digits(piece: &str, marks: NumberMarks) -> bool {
    if read_number(piece, marks).is_none() {
        return false;
    }
    piece.chars().filter(|c| c.is_ascii_digit()).count() > 15
}

// The date General makes of a day and month, or the workbook's own reader of a piece General
// leaves to it.
fn general_date(
    piece: &str,
    marks: NumberMarks,
    dates: YearlessDates,
) -> Option<(CalendarDate, DateShape)> {
    match general(piece, marks, dates) {
        Converted::YearlessDate(date) => Some((date, DateShape::DayMonth)),
        Converted::Typed(text) => read_typed_date(&text).map(|date| (date, DateShape::Full)),
        _ => None,
    }
}

fn general_number_reworded(piece: &str, marks: NumberMarks) -> bool {
    let Some(number) = read_number(piece, marks) else {
        return false;
    };
    if leading_zero_loss(piece, marks) || many_digits(piece, marks) {
        return false;
    }
    let trimmed = piece.trim_matches([' ', '\u{a0}']);
    if !number.eq_ignore_ascii_case(trimmed) {
        return true;
    }
    if trimmed.contains(['e', 'E']) {
        return true;
    }
    trimmed.rfind(marks.decimal()).is_some_and(|dot| {
        let fraction = &trimmed[dot + marks.decimal().len_utf8()..];
        let digits = fraction.trim_end_matches(|c: char| !c.is_ascii_digit());
        digits.ends_with('0')
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yearless_date::ENGLISH_2026;

    const ENGLISH: NumberMarks = NumberMarks::ENGLISH;

    fn becomes_date(piece: &str) -> bool {
        general_date(piece, ENGLISH, ENGLISH_2026).is_some()
    }

    #[test]
    fn step_three_names_every_value_general_would_change() {
        for piece in [
            "007",
            "12345678901234567890",
            "1.10",
            "1E5",
            "1-2-2026",
            "1-2",
        ] {
            assert!(general_changes(piece, ENGLISH, ENGLISH_2026), "{piece}");
        }
        for piece in [
            "abc",
            "42",
            "",
            "12:30",
            "Apt 4",
            "Main St 12",
            "-1-2",
            "@1-2",
        ] {
            assert!(!general_changes(piece, ENGLISH, ENGLISH_2026), "{piece}");
        }
    }

    #[test]
    fn only_what_the_workbook_reads_as_a_date_is_counted_as_one() {
        for piece in [
            "1/2/2026",
            "1-2-26",
            "2026-01-02",
            "Jan/2/2026",
            "2/29/1900",
            "1-2",
            "MAR1",
            "2-Mar",
        ] {
            assert!(becomes_date(piece), "{piece}");
        }
        for piece in [
            "13-13",
            "A1-2",
            "Apt 4",
            "Main St 12",
            "-1-2",
            "@1-2",
            "AB12",
            "007",
        ] {
            assert!(!becomes_date(piece), "{piece}");
        }
        for piece in [
            "13/1/2026",
            "2/29/2025",
            "1/2/202",
            " 1/2/2026",
            "1/2/2026 ",
            "1/2/1899",
            "1/2-3/4",
        ] {
            assert!(!becomes_date(piece), "{piece}");
        }
    }

    #[test]
    fn a_day_before_the_1904_system_is_no_date_there() {
        let date = |piece| general_date(piece, ENGLISH, ENGLISH_2026).map(|(date, _)| date);
        let before = date("12/31/1903");
        let first = date("1/1/1904");
        assert!(before.is_some_and(|date| date.fits(DateSystem::Date1900)));
        assert!(before.is_some_and(|date| !date.fits(DateSystem::Date1904)));
        assert!(first.is_some_and(|date| date.fits(DateSystem::Date1904)));
    }

    #[test]
    fn each_general_loss_is_counted_apart() {
        assert!(leading_zero_loss("007", ENGLISH));
        assert!(leading_zero_loss("042", ENGLISH));
        assert!(!leading_zero_loss("0.5", ENGLISH));
        assert!(!leading_zero_loss("42", ENGLISH));
        assert!(many_digits("4111111111111111", ENGLISH));
        assert!(!many_digits("007", ENGLISH));
        assert!(general_number_reworded("1E5", ENGLISH));
        assert!(general_number_reworded("1,234", ENGLISH));
        assert!(general_number_reworded("1.10", ENGLISH));
        assert!(!general_number_reworded("42", ENGLISH));
        assert!(!general_number_reworded("007", ENGLISH));
    }
}
