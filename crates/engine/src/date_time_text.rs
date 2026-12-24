// The text Excel's formula bar shows for a date or a time, whatever the format of its cell: the
// short date of the interface language, two spaces and the time with its seconds. Editing a cell
// starts from it, Find reads it, and typing reads it back.

use ironcalc::base::formatter::dates::split_serial;
use ironcalc::base::formatter::format::format_number_with_date_system;
use ironcalc::base::formatter::lexer::{Lexer, Token};
use ironcalc::base::locale::get_default_locale;
use zenkai_types::Language;

use crate::date_system::DateSystem;
use crate::workbook::is_date_format;

const DATE_TIME_GAP: &str = "  ";

// What a number format shows a number as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moment {
    // A date, with or without a time.
    Date,
    // A time of day or a number of hours, minutes or seconds.
    Time,
}

impl Moment {
    pub(crate) fn of_code(code: &str) -> Option<Moment> {
        if !shows_a_date_or_time(code) {
            return None;
        }
        Some(if is_date_format(code) {
            Moment::Date
        } else {
            Moment::Time
        })
    }
}

fn shows_a_date_or_time(code: &str) -> bool {
    let mut lexer = Lexer::new(code);
    loop {
        match lexer.next_token() {
            Token::EOF => return false,
            Token::Hour
            | Token::HourPadded
            | Token::Second
            | Token::SecondPadded
            | Token::ElapsedHour
            | Token::ElapsedHourPadded
            | Token::ElapsedMinute
            | Token::ElapsedMinutePadded
            | Token::ElapsedSecond
            | Token::ElapsedSecondPadded => return true,
            token if token.is_date() => return true,
            _ => {}
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Parts {
    Date,
    // What follows the date in the text, and what the value adds to that date: a part of the
    // day, or a little less than nothing when the clock rounds up to midnight.
    DateAndTime { after: String, time: f64 },
    Time,
}

// The short date of `language`, which typing reads back as the same day.
pub(crate) fn short_date_code(language: Language) -> &'static str {
    match language {
        Language::English => "m/d/yyyy",
        Language::Spanish => "d/m/yyyy",
    }
}

// `None` for a number that is no date, such as a negative one, which reads as a number.
pub(crate) fn date_time_text(
    value: f64,
    moment: Moment,
    language: Language,
    days: DateSystem,
) -> Option<(String, Parts)> {
    if value < 0.0 {
        return None;
    }
    let clock = match language {
        Language::English => "h:mm:ss AM/PM",
        Language::Spanish => "h:mm:ss",
    };
    // The clock can round to the next midnight, and the date beside it is that day's.
    let (day, _) = split_serial(value, 1);
    // Day 0 is no day of the calendar in the 1900 system, but 1 January 1904 in the other.
    let has_date = day > 0 || (days == DateSystem::Date1904 && moment == Moment::Date);
    if !has_date {
        return Some((shown_as(value, clock, days)?, Parts::Time));
    }
    let day = day as f64;
    let date = shown_as(day, short_date_code(language), days)?;
    let time = value - day;
    if time == 0.0 {
        return Some((date, Parts::Date));
    }
    let after = format!("{DATE_TIME_GAP}{}", shown_as(value, clock, days)?);
    Some((format!("{date}{after}"), Parts::DateAndTime { after, time }))
}

fn shown_as(value: f64, code: &str, days: DateSystem) -> Option<String> {
    let shown = format_number_with_date_system(value, code, get_default_locale(), days.into());
    shown.error.is_none().then_some(shown.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_shows_a_date_a_time_or_neither() {
        for code in ["d-mmm", "dd/mm/yyyy", "mmm-yy", "dddd", "d/m/yyyy h:mm"] {
            assert_eq!(Moment::of_code(code), Some(Moment::Date), "{code}");
        }
        for code in ["h:mm", "mm:ss.0", "[h]:mm", "h AM/PM", "ss"] {
            assert_eq!(Moment::of_code(code), Some(Moment::Time), "{code}");
        }
        for code in ["general", "0.00", "@", "0%"] {
            assert_eq!(Moment::of_code(code), None, "{code}");
        }
    }

    #[test]
    fn the_first_day_of_1904_is_a_date_only_in_a_cell_that_shows_dates() {
        let text = |value, moment, days| {
            date_time_text(value, moment, Language::English, days).map(|(text, _)| text)
        };
        let in_1904 = |value, moment| text(value, moment, DateSystem::Date1904);
        assert_eq!(in_1904(0.0, Moment::Date).as_deref(), Some("1/1/1904"));
        assert_eq!(
            in_1904(0.4375, Moment::Date).as_deref(),
            Some("1/1/1904  10:30:00 AM")
        );
        assert_eq!(
            in_1904(0.4375, Moment::Time).as_deref(),
            Some("10:30:00 AM")
        );
        assert_eq!(
            text(0.4375, Moment::Date, DateSystem::Date1900).as_deref(),
            Some("10:30:00 AM")
        );
        assert_eq!(in_1904(-0.5, Moment::Time), None);
    }
}
