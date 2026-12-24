// A time typed as `10:30`, `10:30:15 PM` or `10 PM`, a number of hours, or a full date with its
// time, read as Excel reads them. Text Excel may read in some other way is left as text.

use ironcalc::base::formatter::clock::{DAY_MILLISECONDS, read_clock};
use zenkai_types::Language;

use crate::date_system::DateSystem;
use crate::date_time_text::short_date_code;
use crate::day_first_date::{DayFirst, read_day_first};
use crate::text_numbers::{CalendarDate, read_typed_date};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypedTime {
    // Days, the unit of a date serial.
    pub(crate) value: f64,
    // The format Excel gives a General cell.
    pub(crate) format: String,
}

pub(crate) fn read_time(text: &str, language: Language, days: DateSystem) -> Option<TypedTime> {
    if let Some(clock) = read_clock(text) {
        return Some(TypedTime {
            value: clock.days,
            format: clock.format.to_string(),
        });
    }
    let (date, clock) = text.split_once(' ')?;
    // Two spaces, as Excel's formula bar writes them, or any other number.
    let time = read_clock(clock.trim_start_matches(' ')).filter(|time| time.follows_a_date())?;
    let day = full_date(date, language, days)?.serial(days)?;
    Some(TypedTime {
        value: day as f64 + time.days,
        format: format!("{} h:mm", short_date_code(language)),
    })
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
// it does, else written with every part. `None` for a value no typed time gives.
pub fn clock_text(shown: &str, day: f64, value: f64) -> Option<String> {
    let reads_back = |text: &str| read_clock(text).is_some_and(|time| day + time.days == value);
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
        text.push_str(&format!(".{thousandths:03}"));
    }
    reads_back(&text).then_some(text)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_date_counts_from_the_first_day_of_the_workbook() {
        let read = |text, days| read_time(text, Language::English, days).map(|time| time.value);
        assert_eq!(read("1/2/1904 12:00", DateSystem::Date1900), Some(1_463.5));
        assert_eq!(read("1/2/1904 12:00", DateSystem::Date1904), Some(1.5));
        assert_eq!(read("1/2/1903 12:00", DateSystem::Date1904), None);
        assert_eq!(read("2/29/1900 12:00", DateSystem::Date1900), Some(60.5));
        assert_eq!(read("12/31/1899 12:00", DateSystem::Date1900), None);
    }

    #[test]
    fn the_text_of_a_time_reads_back_as_its_value() {
        let text = |shown, day: f64, time: f64| clock_text(shown, day, day + time);
        assert_eq!(text("10:30 AM", 0.0, 0.4375).as_deref(), Some("10:30 AM"));
        assert_eq!(
            text("02:03.5", 0.0, 3_723.5 / 86_400.0).as_deref(),
            Some("1:02:03.500")
        );
        assert_eq!(
            text("23:49", 44_730.0, 85_755.0 / 86_400.0).as_deref(),
            Some("23:49:15")
        );
        assert_eq!(text("25:30:00", 0.0, 1.0625).as_deref(), Some("25:30:00"));
        assert_eq!(text("0:00", 0.0, 1e-9), None);
        assert_eq!(text("-1:00", 0.0, -1.0 / 24.0), None);
        assert_eq!(text("", 0.0, f64::MAX), None);
    }

    proptest! {
        #[test]
        fn any_text_reads_without_panicking(
            text in prop_oneof![any::<String>(), "[0-9:. apmAPM/-]{0,24}"],
            spanish in any::<bool>(),
        ) {
            let language = if spanish { Language::Spanish } else { Language::English };
            if let Some(time) = read_time(&text, language, DateSystem::Date1900) {
                prop_assert!((0.0..2_958_466.0).contains(&time.value));
            }
        }
    }
}
