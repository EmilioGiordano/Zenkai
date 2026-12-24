// A time typed as `10:30`, `10:30:15 PM` or `10 PM`, a number of hours, or a full date with its
// time, read as Excel reads them. Text Excel may read in some other way is left as text.

use zenkai_types::Language;

use crate::date_system::DateSystem;
use crate::date_time_text::short_date_code;
use crate::day_first_date::{DayFirst, read_day_first};
use crate::text_numbers::{CalendarDate, read_typed_date};
use crate::yearless_date::small_number;

const DAY_MILLISECONDS: f64 = 86_400_000.0;
// Excel takes times up to 9999:59:59.
const MAX_HOUR_DIGITS: usize = 4;

const ELAPSED: &str = "[h]:mm:ss";
// Excel shows a time with a fraction of a second without its hours; deliberate.
const TENTHS: &str = "mm:ss.0";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TypedTime {
    // Days, the unit of a date serial.
    pub(crate) value: f64,
    // The format Excel gives a General cell.
    pub(crate) format: String,
}

pub(crate) fn read_time(text: &str, language: Language, days: DateSystem) -> Option<TypedTime> {
    if let Some((value, format)) = read_clock(text) {
        return Some(TypedTime {
            value,
            format: format.to_string(),
        });
    }
    let (date, clock) = text.split_once(' ')?;
    // Two spaces, as Excel's formula bar writes them, or any other number.
    let (time, format) = read_clock(clock.trim_start_matches(' '))?;
    if [ELAPSED, TENTHS].contains(&format) {
        return None;
    }
    let day = full_date(date, language, days)?.serial(days)?;
    Some(TypedTime {
        value: day as f64 + time,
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

#[derive(Clone, Copy)]
enum Half {
    Am,
    Pm,
}

impl Half {
    fn read(text: &str) -> Option<Half> {
        match text.to_ascii_lowercase().as_str() {
            "am" | "a" => Some(Half::Am),
            "pm" | "p" => Some(Half::Pm),
            _ => None,
        }
    }

    fn hour(self, hour: u32) -> Option<u32> {
        let from = match self {
            Half::Am => 0,
            Half::Pm => 12,
        };
        (1..=12).contains(&hour).then_some(hour % 12 + from)
    }
}

// The days and the format of a time of day or a number of hours.
fn read_clock(text: &str) -> Option<(f64, &'static str)> {
    let (time, half) = match text.split_once(' ') {
        Some((time, half)) => (time, Some((Half::read(half)?, half.len()))),
        None => (text, None),
    };
    let (whole, fraction) = match time.split_once('.') {
        Some((whole, fraction)) => (whole, Some(milliseconds(fraction)?)),
        None => (time, None),
    };
    let mut parts = whole.split(':');
    let first = hours(parts.next()?)?;
    let rest = parts.map(small_number).collect::<Option<Vec<u32>>>()?;
    let (hour, minute, second, format) = match (rest.as_slice(), half, fraction) {
        // Excel is only known to take the hour alone before a whole AM or PM.
        ([], Some((half, 2)), None) => (half.hour(first)?, 0, 0, "h:mm AM/PM"),
        (&[minute], Some((half, _)), None) => (half.hour(first)?, minute, 0, "h:mm AM/PM"),
        (&[minute, second], Some((half, _)), None) => {
            (half.hour(first)?, minute, second, "h:mm:ss AM/PM")
        }
        (&[minute], None, None) if first < 24 => (first, minute, 0, "h:mm"),
        (&[minute, second], None, None) if first < 24 => (first, minute, second, "h:mm:ss"),
        (&[minute], None, None) => (first, minute, 0, ELAPSED),
        (&[minute, second], None, None) => (first, minute, second, ELAPSED),
        // With a fraction, two numbers are minutes and seconds.
        (&[second], None, Some(_)) => (0, first, second, TENTHS),
        (&[minute, second], None, Some(_)) if first < 24 => (first, minute, second, TENTHS),
        _ => return None,
    };
    if minute > 59 || second > 59 {
        return None;
    }
    let seconds = (hour * 60 + minute) * 60 + second;
    let total = f64::from(seconds) * 1000.0 + f64::from(fraction.unwrap_or(0));
    Some((total / DAY_MILLISECONDS, format))
}

// The time of `value` past `day` as text that typing reads back as the same value: `shown` when
// it does, else written with every part. `None` for a value no typed time gives.
pub fn clock_text(shown: &str, day: f64, value: f64) -> Option<String> {
    let reads_back = |text: &str| read_clock(text).is_some_and(|(time, _)| day + time == value);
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

fn hours(text: &str) -> Option<u32> {
    if !(1..=MAX_HOUR_DIGITS).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

// One to three digits after the point.
fn milliseconds(text: &str) -> Option<u32> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let scale = match text.len() {
        1 => 100,
        2 => 10,
        3 => 1,
        _ => return None,
    };
    Some(text.parse::<u32>().ok()? * scale)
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
