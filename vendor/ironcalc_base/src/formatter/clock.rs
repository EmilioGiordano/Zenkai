//! Times written as `10:30`, `10:30:15 PM`, `10 PM` or `25:30`, read as Excel reads what is typed
//! in a cell. Text Excel may read in some other way is not a time here.

pub const DAY_MILLISECONDS: f64 = 86_400_000.0;
// Excel takes times up to 9999:59:59.
const MAX_HOUR_DIGITS: usize = 4;

const ELAPSED: &str = "[h]:mm:ss";
// Excel shows a time with a fraction of a second without its hours; deliberate.
const TENTHS: &str = "mm:ss.0";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    /// Days, the unit of a date serial.
    pub days: f64,
    /// The format Excel gives a General cell.
    pub format: &'static str,
}

impl Clock {
    /// Whether it can be written after a date: a time of day with no fraction of a second.
    pub fn follows_a_date(&self) -> bool {
        ![ELAPSED, TENTHS].contains(&self.format)
    }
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

/// The time of day or the number of hours `text` writes.
pub fn read_clock(text: &str) -> Option<Clock> {
    let (time, half) = match text.split_once(' ') {
        Some((time, half)) => (time, Some((Half::read(half)?, half.len()))),
        None => (text, None),
    };
    let (whole, fraction) = match time.split_once('.') {
        Some((whole, fraction)) => (whole, Some(milliseconds(fraction)?)),
        None => (time, None),
    };
    let mut parts = whole.split(':');
    let first = digits(parts.next()?, MAX_HOUR_DIGITS)?;
    let rest = parts
        .map(|part| digits(part, 2))
        .collect::<Option<Vec<u32>>>()?;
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
    Some(Clock {
        days: total / DAY_MILLISECONDS,
        format,
    })
}

fn digits(text: &str, at_most: usize) -> Option<u32> {
    if !(1..=at_most).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

// One to three digits after the point.
fn milliseconds(text: &str) -> Option<u32> {
    let scale = match text.len() {
        1 => 100,
        2 => 10,
        3 => 1,
        _ => return None,
    };
    Some(digits(text, 3)? * scale)
}
