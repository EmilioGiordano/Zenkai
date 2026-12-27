// A time typed as `10:30`, `10:30:15 PM` or `10 PM`, a number of hours, or a full date with its
// time, read as Excel reads them. Text Excel may read in some other way is left as text.

use ironcalc::base::formatter::clock::{Clock, ClockForm, read_clock, split_date_and_clock};
use zenkai_types::Language;

use crate::date_system::DateSystem;
use crate::date_time_text::short_date_code;
use crate::day_first_date::{DayFirst, read_day_first};
use crate::text_numbers::{CalendarDate, read_typed_date};
use crate::yearless_date::{YearlessDates, read_yearless_date};

const DAY_MILLISECONDS: f64 = 86_400_000.0;
// 1 March 1900. A csv save has no text for a date before it, so such a field stays as it is.
const FIRST_WRITTEN_DATE: f64 = 61.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypedTime {
    // Days, the unit of a date serial.
    pub(crate) value: f64,
    // The format Excel gives a General cell, or `None` where the cell stays General.
    pub(crate) format: Option<String>,
}

pub(crate) fn read_time(text: &str, dates: YearlessDates, days: DateSystem) -> Option<TypedTime> {
    let language = dates.language;
    let decimal = match language {
        Language::English => '.',
        Language::Spanish => ',',
    };
    if let Some(clock) = read_clock(text, decimal) {
        return Some(TypedTime {
            value: clock.days,
            format: clock.format().map(str::to_string),
        });
    }
    let (date, clock) = split_date_and_clock(text, decimal)?;
    // Excel is not known to read a date without a year after its time.
    let date_first = text.starts_with(date);
    let date = full_date(date, language, days)
        .or_else(|| read_yearless_date(date, dates).filter(|date| date_first && date.fits(days)))?;
    on_date(date, clock, language, days)
}

fn on_date(
    date: CalendarDate,
    clock: Clock,
    language: Language,
    days: DateSystem,
) -> Option<TypedTime> {
    let value = date.serial(days)? as f64 + clock.days;
    (value < days.last_serial() + 1.0).then(|| TypedTime {
        value,
        // Excel leaves a date with 24 hours or more General; deliberate.
        format: (clock.form != ClockForm::Elapsed)
            .then(|| format!("{} h:mm", short_date_code(language))),
    })
}

// A field of a csv whose dates are written as in `dates`, which Excel reads in fewer forms than
// what is typed: a date with dots before a time is text.
pub(crate) fn read_csv_time(field: &str, dates: Language, days: DateSystem) -> Option<TypedTime> {
    if let Some(clock) = read_clock(field, '.') {
        let is_read = matches!(clock.form, ClockForm::TimeOfDay { .. } | ClockForm::Elapsed);
        return is_read.then(|| TypedTime {
            value: clock.days,
            format: clock.format().map(str::to_string),
        });
    }
    let (date, clock) = split_date_and_clock(field, '.')?;
    if date.contains('.') {
        return None;
    }
    on_date(full_date(date, dates, days)?, clock, dates, days)
        .filter(|time| time.value >= FIRST_WRITTEN_DATE)
}

fn full_date(text: &str, language: Language, days: DateSystem) -> Option<CalendarDate> {
    if language == Language::Spanish
        && let Some(read) = read_day_first(text, days)
    {
        return match read {
            DayFirst::Date { date, .. } => Some(date),
            DayFirst::Text => None,
        };
    }
    read_typed_date(text).filter(|date| date.fits(days))
}

// The time of `value` past `day` as text that typing reads back as the same value: `shown` when
// it does, else written with every part. `decimal` is the mark before a fraction of a second.
// `None` for a value finer than a millisecond or of no typed time.
pub fn clock_text(shown: &str, decimal: char, day: f64, value: f64) -> Option<String> {
    let reads_back =
        |text: &str| read_clock(text, decimal).is_some_and(|time| day + time.days == value);
    if reads_back(shown) {
        return Some(shown.to_string());
    }
    let total = ((value - day) * DAY_MILLISECONDS).round() as i64;
    let (seconds, thousandths) = (total / 1000, total % 1000);
    let mut text = format!("{}:{:02}", seconds / 3600, seconds / 60 % 60);
    if seconds % 60 != 0 || thousandths != 0 {
        text.push_str(&format!(":{:02}", seconds % 60));
    }
    if thousandths != 0 {
        text.push_str(&format!("{decimal}{thousandths:03}"));
    }
    reads_back(&text).then_some(text)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::yearless_date::ENGLISH_2026;

    #[test]
    fn a_date_counts_from_the_first_day_of_the_workbook() {
        let read = |text, days| read_time(text, ENGLISH_2026, days).map(|time| time.value);
        assert_eq!(read("1/2/1904 12:00", DateSystem::Date1900), Some(1_463.5));
        assert_eq!(read("1/2/1904 12:00", DateSystem::Date1904), Some(1.5));
        assert_eq!(read("1/2/1903 12:00", DateSystem::Date1904), None);
        assert_eq!(read("2/29/1900 12:00", DateSystem::Date1900), Some(60.5));
        assert_eq!(read("12/31/1899 12:00", DateSystem::Date1900), None);
    }

    #[test]
    fn the_text_of_a_time_reads_back_as_its_value() {
        let text = |shown, day: f64, time: f64| clock_text(shown, '.', day, day + time);
        assert_eq!(text("10:30 AM", 0.0, 0.4375).as_deref(), Some("10:30 AM"));
        assert_eq!(
            text("02:03.5", 0.0, 3_723.5 / 86_400.0).as_deref(),
            Some("1:02:03.500")
        );
        assert_eq!(
            text("23:49", 44_730.0, 85_755.0 / 86_400.0).as_deref(),
            Some("23:49:15")
        );
        assert_eq!(
            clock_text("10:30.5", ',', 0.0, 630.5 / 86_400.0).as_deref(),
            Some("0:10:30,500")
        );
        assert_eq!(text("25:30:00", 0.0, 1.0625).as_deref(), Some("25:30:00"));
        assert_eq!(text("0:00", 0.0, 1e-9), None);
        assert_eq!(text("-1:00", 0.0, -1.0 / 24.0), None);
        assert_eq!(text("", 0.0, f64::MAX), None);
    }

    proptest! {
        #[test]
        fn any_text_reads_without_panicking(
            text in prop_oneof![any::<String>(), "[0-9:., apmAPM/-]{0,24}"],
            spanish in any::<bool>(),
        ) {
            let language = if spanish { Language::Spanish } else { Language::English };
            let dates = YearlessDates { language, this_year: 2026 };
            if let Some(time) = read_time(&text, dates, DateSystem::Date1900) {
                prop_assert!((0.0..2_958_466.0).contains(&time.value));
            }
        }
    }
}
