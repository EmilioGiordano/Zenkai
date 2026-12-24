//! Times written as `10:30`, `10:30:15 PM`, `10 PM` or `25:30`, read as Excel reads what is typed
//! in a cell. Text Excel may read in some other way is not a time here.

const DAY_SECONDS: u64 = 86_400;
// Excel takes times up to 9999:59:59.
const MAX_HOUR_DIGITS: usize = 4;
// A day in units of the last of these digits still fits a double exactly, and the digits after
// them are finer than the value can hold.
const MAX_FRACTION_DIGITS: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockForm {
    TimeOfDay {
        format: &'static str,
    },
    /// `10:`, the hour alone.
    OpenHour,
    /// More hours than a day has.
    Elapsed,
    /// Minutes or seconds from 60 to 99, as in `10:75`.
    Overflowing,
    /// With a fraction of a second.
    Fraction,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    /// Days, the unit of a date serial.
    pub days: f64,
    pub form: ClockForm,
}

impl Clock {
    /// The format Excel gives a General cell, which stays General when there is none.
    pub fn format(&self) -> Option<&'static str> {
        match self.form {
            ClockForm::TimeOfDay { format } => Some(format),
            ClockForm::OpenHour => Some("h:mm"),
            ClockForm::Elapsed => Some("[h]:mm:ss"),
            ClockForm::Overflowing => None,
            // Excel shows a fraction of a second without the hours; deliberate.
            ClockForm::Fraction => Some("mm:ss.0"),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Half {
    Am,
    Pm,
}

impl Half {
    fn read(text: &str) -> Option<Half> {
        let is = |name: &str| text.eq_ignore_ascii_case(name);
        if is("am") || is("a") {
            Some(Half::Am)
        } else if is("pm") || is("p") {
            Some(Half::Pm)
        } else {
            None
        }
    }

    fn hour(self, hour: u32) -> Option<u32> {
        match self {
            // Excel reads `0:30 AM`; it is not known to read `0:30 PM`.
            Half::Am if hour <= 12 => Some(hour % 12),
            Half::Pm if (1..=12).contains(&hour) => Some(hour % 12 + 12),
            _ => None,
        }
    }
}

/// The time of day or the number of hours `text` writes. `decimal` is the mark before a fraction
/// of a second.
pub fn read_clock(text: &str, decimal: char) -> Option<Clock> {
    if let Some((time, half)) = text.split_once(' ') {
        // Excel reads `10:30 AM ` too.
        return clock_of_half(time, Half::read(half.trim_end_matches(' '))?);
    }
    if let Some((time, fraction)) = text.split_once(decimal) {
        return clock_with_fraction(time, fraction);
    }
    if let Some(hour) = text.strip_suffix(':') {
        let hour = digits(hour, 2).filter(|hour| *hour < 24)?;
        return clock((hour, 0, 0), ClockForm::OpenHour);
    }
    let (hour, minute, second) = parts(text)?;
    let with_seconds = second.is_some();
    let (minute, second) = (minute?, second.unwrap_or(0));
    let form = match (minute > 59, second > 59) {
        (false, false) if hour > 23 => ClockForm::Elapsed,
        (false, false) if with_seconds => ClockForm::TimeOfDay { format: "h:mm:ss" },
        (false, false) => ClockForm::TimeOfDay { format: "h:mm" },
        (true, true) => return None,
        _ if hour > 23 => return None,
        _ => ClockForm::Overflowing,
    };
    clock((hour, minute, second), form)
}

fn clock_of_half(time: &str, half: Half) -> Option<Clock> {
    let (hour, minute, second) = parts(time)?;
    let format = match second {
        Some(_) => "h:mm:ss AM/PM",
        None => "h:mm AM/PM",
    };
    let (minute, second) = (minute.unwrap_or(0), second.unwrap_or(0));
    if minute > 59 || second > 59 {
        return None;
    }
    clock(
        (half.hour(hour)?, minute, second),
        ClockForm::TimeOfDay { format },
    )
}

fn clock_with_fraction(time: &str, fraction: &str) -> Option<Clock> {
    // Two numbers are minutes and seconds.
    let (hour, minute, second) = match parts(time)? {
        (hour, Some(minute), Some(second)) => (hour, minute, second),
        (minute, Some(second), None) => (0, minute, second),
        _ => return None,
    };
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let kept = &fraction[..fraction.len().min(MAX_FRACTION_DIGITS)];
    let scale = 10_u64.pow(kept.len() as u32);
    let units = seconds((hour, minute, second)) * scale + kept.parse::<u64>().ok()?;
    Some(Clock {
        days: units as f64 / (DAY_SECONDS * scale) as f64,
        form: ClockForm::Fraction,
    })
}

fn clock(time: (u32, u32, u32), form: ClockForm) -> Option<Clock> {
    Some(Clock {
        days: seconds(time) as f64 / DAY_SECONDS as f64,
        form,
    })
}

fn seconds((hour, minute, second): (u32, u32, u32)) -> u64 {
    u64::from((hour * 60 + minute) * 60 + second)
}

/// A date and the time of day or the hours written after it, or a time of day and the date after
/// it, with spaces between them.
pub fn split_date_and_clock(text: &str, decimal: char) -> Option<(&str, Clock)> {
    let (first, rest) = text.split_once(' ')?;
    // Two spaces, as Excel's formula bar writes them, or any other number.
    let rest = rest.trim_start_matches(' ');
    let time_of_day = |clock: &Clock| matches!(clock.form, ClockForm::TimeOfDay { .. });
    if let Some(clock) = read_clock(rest, decimal)
        .filter(|clock| time_of_day(clock) || clock.form == ClockForm::Elapsed)
    {
        return Some((first, clock));
    }
    let clock = read_clock(first, decimal).filter(time_of_day)?;
    Some((rest, clock))
}

/// Whether an input is a time or two rows after a sign, as `-10:30` or `-10:300`. It is entered as
/// text, not as a formula over those rows that may read its own cell. That is deliberate: Excel
/// takes `-10:30` as that formula and refuses `+10:30`.
pub(crate) fn is_signed_time_or_rows(input: &str) -> bool {
    let Some(unsigned) = input.strip_prefix(['+', '-']) else {
        return false;
    };
    let unsigned = unsigned.trim();
    let is_row = |row: &str| !row.is_empty() && row.bytes().all(|b| b.is_ascii_digit());
    let is_rows = unsigned
        .split_once(':')
        .is_some_and(|(first, last)| is_row(first) && is_row(last));
    is_rows
        || ['.', ',']
            .iter()
            .any(|mark| read_clock(unsigned, *mark).is_some())
}

// One to three numbers with `:` between them.
fn parts(text: &str) -> Option<(u32, Option<u32>, Option<u32>)> {
    let mut parts = text.split(':');
    let first = digits(parts.next()?, MAX_HOUR_DIGITS)?;
    let second = parts.next().map(|part| digits(part, 2));
    let third = parts.next().map(|part| digits(part, 2));
    if parts.next().is_some() || second == Some(None) || third == Some(None) {
        return None;
    }
    Some((first, second.flatten(), third.flatten()))
}

fn digits(text: &str, at_most: usize) -> Option<u32> {
    if !(1..=at_most).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}
