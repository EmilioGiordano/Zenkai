// The numbers and dates of Text to Columns pieces, read as Excel's import reads them.

use crate::date_system::DateSystem;
use crate::series::ymd_to_serial;
use crate::text_convert::{ImportDateOrder, NumberMarks, TrailingMinus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DatePart {
    Day,
    Month,
    Year,
}

fn date_parts(order: ImportDateOrder) -> [DatePart; 3] {
    use DatePart::{Day, Month, Year};
    match order {
        ImportDateOrder::Dmy => [Day, Month, Year],
        ImportDateOrder::Mdy => [Month, Day, Year],
        ImportDateOrder::Ymd => [Year, Month, Day],
        ImportDateOrder::Myd => [Month, Year, Day],
        ImportDateOrder::Dym => [Day, Year, Month],
        ImportDateOrder::Ydm => [Year, Day, Month],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarDate {
    year: u32,
    month: u32,
    day: u32,
}

impl CalendarDate {
    pub(crate) fn new(year: u32, month: u32, day: u32) -> Option<CalendarDate> {
        // Excel treats 1900 as a leap year; kept for date serial compatibility.
        let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100))
            || year.is_multiple_of(400)
            || year == 1900;
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        ((1900..=9999).contains(&year) && (1..=days).contains(&day)).then_some(CalendarDate {
            year,
            month,
            day,
        })
    }

    pub(crate) fn fits(self, days: DateSystem) -> bool {
        match days {
            DateSystem::Date1900 => true,
            DateSystem::Date1904 => self.year >= 1904,
        }
    }

    pub(crate) fn serial(self, days: DateSystem) -> Option<i64> {
        ymd_to_serial(i64::from(self.year), self.month, self.day, days)
    }

    // The engine reads a four-digit year first as an ISO date, in the workbook's date system.
    pub(crate) fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

const CURRENCIES: [char; 2] = ['$', '€'];

// A number written with `marks`: a sign first or, when Trailing minus is on, a minus last;
// `$` or `€` before or after it; a percent sign last; grouping in threes; an exponent only
// on a plain number. `None` for anything else.
pub(crate) fn read_number(piece: &str, marks: NumberMarks) -> Option<String> {
    let text = piece.trim_matches([' ', '\u{a0}']);
    let (mut negative, mut rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if !negative
        && marks.trailing_minus() == TrailingMinus::Negative
        && let Some(body) = rest.strip_suffix('-')
    {
        negative = true;
        rest = body.trim_end();
    }
    let (rest, percent) = match rest.strip_suffix('%') {
        Some(body) => (body.trim_end(), "%"),
        None => (rest, ""),
    };
    let (rest, currency) = match rest.strip_prefix(CURRENCIES) {
        Some(body) => (body.trim_start(), &rest[..rest.len() - body.len()]),
        None => match rest.strip_suffix(CURRENCIES) {
            Some(body) => (body.trim_end(), &rest[body.len()..]),
            None => (rest, ""),
        },
    };
    let currency = currency.trim();
    let digits = number_digits(rest, marks)?;
    if digits.exponent.is_some() && !(currency.is_empty() && percent.is_empty()) {
        return None;
    }
    let mut plain = if digits.whole.is_empty() {
        "0".to_string()
    } else {
        digits.whole
    };
    if !digits.fraction.is_empty() {
        plain.push('.');
        plain.push_str(&digits.fraction);
    }
    if let Some(exponent) = &digits.exponent {
        plain.push('e');
        plain.push_str(exponent);
    }
    if !plain.parse::<f64>().is_ok_and(f64::is_finite) {
        return None;
    }
    let sign = if negative { "-" } else { "" };
    Some(format!("{sign}{currency}{plain}{percent}"))
}

struct NumberDigits {
    whole: String,
    fraction: String,
    exponent: Option<String>,
}

fn number_digits(text: &str, marks: NumberMarks) -> Option<NumberDigits> {
    let mut chars = text.chars().peekable();
    let mut whole = String::new();
    let mut groups = Vec::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            whole.push(c);
        } else if marks.is_thousands(c) {
            groups.push(whole.len());
        } else {
            break;
        }
        chars.next();
    }
    let first_group = groups.first().copied().unwrap_or(whole.len());
    let grouped_in_threes = groups.windows(2).all(|pair| pair[1] - pair[0] == 3)
        && groups.last().is_none_or(|last| whole.len() - last == 3);
    if !groups.is_empty() && !((1..=3).contains(&first_group) && grouped_in_threes) {
        return None;
    }
    let mut fraction = String::new();
    if chars.next_if_eq(&marks.decimal()).is_some() {
        while let Some(c) = chars.next_if(char::is_ascii_digit) {
            fraction.push(c);
        }
    }
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let mut exponent = None;
    if chars.next_if(|c| matches!(c, 'e' | 'E')).is_some() {
        let mut written = String::new();
        if let Some(sign) = chars.next_if(|c| matches!(c, '+' | '-')) {
            written.push(sign);
        }
        let before = written.len();
        while let Some(c) = chars.next_if(char::is_ascii_digit) {
            written.push(c);
        }
        if written.len() == before {
            return None;
        }
        exponent = Some(written);
    }
    chars.next().is_none().then_some(NumberDigits {
        whole,
        fraction,
        exponent,
    })
}

// Day, month and year in `order`, split by one of `/ - .` or a space, or written together as
// six or eight digits. Excel reads a year of one or two digits as 2000 to 2029 below 30 and
// 1930 to 1999 from 30 on; that is kept, deliberately.
pub(crate) fn read_date(text: &str, order: ImportDateOrder) -> Option<CalendarDate> {
    let parts = date_parts(order);
    let pieces: Vec<&str> = if text.bytes().all(|b| b.is_ascii_digit()) {
        let year_width = match text.len() {
            8 => 4,
            6 => 2,
            _ => return None,
        };
        let mut start = 0;
        parts
            .iter()
            .map(|part| {
                let width = if *part == DatePart::Year {
                    year_width
                } else {
                    2
                };
                let piece = &text[start..start + width];
                start += width;
                piece
            })
            .collect()
    } else {
        let pieces: Vec<&str> = text.split(['/', '-', '.', ' ']).collect();
        let widths_fit = pieces.len() == 3
            && pieces.iter().zip(parts).all(|(piece, part)| {
                let allowed: &[usize] = match part {
                    DatePart::Year => &[1, 2, 4],
                    DatePart::Day | DatePart::Month => &[1, 2],
                };
                allowed.contains(&piece.len()) && piece.bytes().all(|b| b.is_ascii_digit())
            });
        if !widths_fit {
            return None;
        }
        pieces
    };
    let mut date = (0, 0, 0);
    for (piece, part) in pieces.iter().zip(parts) {
        let value: u32 = piece.parse().ok()?;
        match part {
            DatePart::Day => date.2 = value,
            DatePart::Month => date.1 = value,
            DatePart::Year if piece.len() <= 2 && value < 30 => date.0 = 2000 + value,
            DatePart::Year if piece.len() <= 2 => date.0 = 1900 + value,
            DatePart::Year => date.0 = value,
        }
    }
    CalendarDate::new(date.0, date.1, date.2)
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

// The dates the engine's own reading of typed input accepts, which it does not export; the
// property test `general_counts_the_dates_the_engine_writes` holds them together.
pub(crate) fn read_typed_date(text: &str) -> Option<CalendarDate> {
    let separator = ['/', '-', '.'].into_iter().find(|c| text.contains(*c))?;
    let parts: Vec<&str> = text.split(separator).collect();
    let [first, second, third] = parts[..] else {
        return None;
    };
    let numeric = |part: &str| part.chars().all(char::is_numeric);
    let (year, month, day) = match first.len() {
        4 if numeric(second) && numeric(third) => (first, second, third),
        4 => return None,
        _ => (third, first, second),
    };
    if day.len() > 2 || !matches!(year.len(), 2 | 4) {
        return None;
    }
    let month = match month.len() {
        0..=2 => month.parse().ok()?,
        _ => {
            let named = |name: &&str| *name == month || name[..3] == *month;
            (1..).zip(MONTHS).find(|(_, name)| named(name))?.0
        }
    };
    let year: i32 = match year.parse().ok()? {
        year if year < 30 => 2000 + year,
        year if year < 100 => 1900 + year,
        year => year,
    };
    CalendarDate::new(u32::try_from(year).ok()?, month, day.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: NumberMarks = NumberMarks::ENGLISH;

    fn date(order: ImportDateOrder, text: &str) -> Option<String> {
        read_date(text, order).map(CalendarDate::iso)
    }

    #[test]
    fn grouping_must_come_in_threes() {
        for text in ["1,234,567", "12,345", "-1,000.5"] {
            assert!(read_number(text, ENGLISH).is_some(), "{text}");
        }
        for text in [
            "1,2", "1234,567", ",123", "1,,234", "1,234,56", "1.2.3", "5e", "e5", "",
        ] {
            assert_eq!(read_number(text, ENGLISH), None, "{text}");
        }
    }

    #[test]
    fn dates_read_in_each_order() {
        use ImportDateOrder::*;
        let expected = Some("2026-10-08".to_string());
        assert_eq!(date(Dmy, "8/10/2026"), expected);
        assert_eq!(date(Mdy, "10/8/2026"), expected);
        assert_eq!(date(Ymd, "2026-10-08"), expected);
        assert_eq!(date(Myd, "10.2026.8"), expected);
        assert_eq!(date(Dym, "08 2026 10"), expected);
        assert_eq!(date(Ydm, "2026/8/10"), expected);
        assert_eq!(date(Ymd, "20261008"), expected);
        assert_eq!(date(Dmy, "08102026"), expected);
        assert_eq!(date(Mdy, "100826"), expected);
    }

    #[test]
    fn two_digit_years_follow_excels_window() {
        assert_eq!(
            date(ImportDateOrder::Dmy, "1/2/29").as_deref(),
            Some("2029-02-01")
        );
        assert_eq!(
            date(ImportDateOrder::Dmy, "1/2/30").as_deref(),
            Some("1930-02-01")
        );
        assert_eq!(
            date(ImportDateOrder::Dmy, "1/2/5").as_deref(),
            Some("2005-02-01")
        );
    }

    #[test]
    fn impossible_or_malformed_dates_are_not_dates() {
        use ImportDateOrder::*;
        for (order, text) in [
            (Dmy, "31/4/2026"),
            (Dmy, "29/2/2025"),
            (Mdy, "13/1/2026"),
            (Dmy, "1/1/1899"),
            (Dmy, "1/1/202"),
            (Dmy, "1/1"),
            (Dmy, "1/1/2026/1"),
            (Dmy, "a/b/c"),
            (Dmy, "1//2026"),
            (Ymd, "2026108"),
        ] {
            assert_eq!(date(order, text), None, "{text}");
        }
        assert_eq!(date(Dmy, "29/2/2024").as_deref(), Some("2024-02-29"));
        assert_eq!(date(Dmy, "29/2/1900").as_deref(), Some("1900-02-29"));
        assert_eq!(date(Dmy, "30/2/1900"), None);
    }
}
