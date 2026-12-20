// A date with its year typed under the Spanish interface. Excel es-ES reads it day first; the
// engine's own reading, fixed to English so formulas never change, takes the month first.

use ironcalc::base::locale::get_default_locale;
use zenkai_types::Language;

use crate::date_system::DateSystem;
use crate::text_numbers::CalendarDate;
use crate::yearless_date::{month_named, small_number};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DayFirst {
    // The format code is the one the engine gives a date typed month first, in day order.
    Date { date: CalendarDate, code: String },
    // Text the engine would take for a date month first, which must stay text.
    Text,
}

// Day, month and year split by the first of `/ - .` the text holds, as the engine splits
// them; the month a number or a Spanish name; a year of two or four digits. Excel reads a
// two-digit year as 2000 to 2029 below 30 and 1930 to 1999 from 30 on; kept, deliberately.
pub(crate) fn read_day_first(text: &str, days: DateSystem) -> Option<DayFirst> {
    let (separator, parts) = date_parts(text)?;
    if let Some((date, code)) = day_first(separator, parts).filter(|(date, _)| date.fits(days)) {
        return Some(DayFirst::Date { date, code });
    }
    engine_reads_month_first(parts, days).then_some(DayFirst::Text)
}

// A first part of four characters is the engine's year-month-day, read alike in every language.
fn date_parts(text: &str) -> Option<(char, [&str; 3])> {
    let separator = ['/', '-', '.']
        .into_iter()
        .find(|separator| text.contains(*separator))?;
    let mut split = text.split(separator);
    let parts = [split.next()?, split.next()?, split.next()?];
    (split.next().is_none() && parts[0].len() != 4).then_some((separator, parts))
}

fn day_first(separator: char, [day, month, year]: [&str; 3]) -> Option<(CalendarDate, String)> {
    let day_code = if day.len() == 2 { "dd" } else { "d" };
    let day = small_number(day)?;
    let (month, month_code) = match small_number(month) {
        Some(number) if month.len() == 2 => (number, "mm"),
        Some(number) => (number, "m"),
        None if month.len() == 3 => (month_named(month, Language::Spanish)?, "mmm"),
        None => (month_named(month, Language::Spanish)?, "mmmm"),
    };
    if !year.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (year, year_code) = match (year.len(), year.parse::<u32>().ok()?) {
        (2, short) if short < 30 => (2000 + short, "yy"),
        (2, short) => (1900 + short, "yy"),
        (4, long) => (long, "yyyy"),
        _ => return None,
    };
    let date = CalendarDate::new(year, month, day)?;
    let code = format!("{day_code}{separator}{month_code}{separator}{year_code}");
    Some((date, code))
}

// The engine's English reading: month and day of up to two characters it parses as a number,
// or an English month name exactly as its locale writes it, then a year of two or four.
fn engine_reads_month_first([month, day, year]: [&str; 3], days: DateSystem) -> bool {
    let english = &get_default_locale().dates;
    let month = engine_number(month).or_else(|| {
        (1..)
            .zip(english.months_short.iter().chain(&english.months))
            .find(|(_, name)| *name == month)
            .map(|(number, _): (u32, _)| (number - 1) % 12 + 1)
    });
    let date = match (month, engine_number(day), engine_year(year)) {
        (Some(month), Some(day), Some(year)) => CalendarDate::new(year, month, day),
        _ => None,
    };
    date.is_some_and(|date| date.fits(days))
}

fn engine_number(text: &str) -> Option<u32> {
    if text.len() > 2 {
        return None;
    }
    text.parse().ok()
}

fn engine_year(text: &str) -> Option<u32> {
    if text.len() != 2 && text.len() != 4 {
        return None;
    }
    let year: i32 = text.parse().ok()?;
    let year = if year < 30 {
        2000 + year
    } else if year < 100 {
        1900 + year
    } else {
        year
    };
    u32::try_from(year).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn read(text: &str) -> Option<(String, String)> {
        match read_day_first(text, DateSystem::Date1900)? {
            DayFirst::Date { date, code } => Some((date.iso(), code)),
            DayFirst::Text => Some(("text".to_string(), String::new())),
        }
    }

    fn date(iso: &str, code: &str) -> Option<(String, String)> {
        Some((iso.to_string(), code.to_string()))
    }

    #[test]
    fn the_day_comes_first() {
        assert_eq!(read("1/2/2026"), date("2026-02-01", "d/m/yyyy"));
        assert_eq!(read("31-12-2026"), date("2026-12-31", "dd-mm-yyyy"));
        assert_eq!(read("01.02.26"), date("2026-02-01", "dd.mm.yy"));
        assert_eq!(read("1/2/30"), date("1930-02-01", "d/m/yy"));
    }

    #[test]
    fn a_spanish_month_name_reads_in_any_case() {
        assert_eq!(read("1-feb-2026"), date("2026-02-01", "d-mmm-yyyy"));
        assert_eq!(read("2-ABR-2026"), date("2026-04-02", "d-mmm-yyyy"));
        assert_eq!(read("2-abril-2026"), date("2026-04-02", "d-mmmm-yyyy"));
        assert_eq!(read("3/dic/2026"), date("2026-12-03", "d/mmm/yyyy"));
    }

    // Excel es-ES keeps these as text; the engine alone would read them month first.
    #[test]
    fn what_the_engine_would_read_month_first_stays_text() {
        for text in [
            "1/13/2026",
            "12/31/2026",
            "Apr-2-2026",
            "2/28/2027",
            "+1/13/2026",
        ] {
            assert_eq!(
                read(text),
                Some(("text".to_string(), String::new())),
                "{text}"
            );
        }
    }

    #[test]
    fn anything_else_is_left_to_the_engine() {
        for text in [
            "2026-02-01",
            "2026/2/1",
            "1-2",
            "1/2/3/4",
            "and/or/not",
            "1-Apr-2026",
            "1/2/2026 10:30",
            "1/2/202",
            "13/13/2026",
            " 1/2/2026",
            "=1/2/2026",
            "1/2/2026%",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn a_date_before_the_workbook_calendar_is_no_date() {
        assert_eq!(read_day_first("1/2/1903", DateSystem::Date1904), None);
        assert_eq!(
            read_day_first("2/1/1903", DateSystem::Date1904),
            None,
            "the engine keeps it as text too"
        );
    }

    proptest! {
        #[test]
        fn any_text_reads_without_panicking(text in any::<String>()) {
            if let Some(DayFirst::Date { date, code }) = read_day_first(&text, DateSystem::Date1900) {
                prop_assert!(date.iso().len() == 10);
                prop_assert!(code.starts_with('d'));
            }
        }
    }
}
