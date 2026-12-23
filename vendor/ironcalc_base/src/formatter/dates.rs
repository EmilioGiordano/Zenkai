use chrono::Datelike;
use chrono::Duration;
use chrono::Months;
use chrono::NaiveDate;
use chrono::Weekday;

use crate::constants::EXCEL_DATE_BASE;
use crate::constants::MAXIMUM_DATE_SERIAL_NUMBER;
use crate::constants::MINIMUM_DATE_SERIAL_NUMBER;
use crate::types::DateSystem;

pub const DATE_OUT_OF_RANGE_MESSAGE: &str = "Out of range parameters for date";

// Serial 0 of the 1904 system, 1 January 1904, is serial 1462 of the 1900 system.
const FIRST_1904_DAY_IN_1900: i64 = 1_462;

// Every conversion in this module reads and writes serials of the 1900 system. A workbook's
// own serials move into it where a function or a number format reads them, and back out of
// it where a date is returned.
impl DateSystem {
    // No 1904 serial is negative, so a negative one stays negative and out of range in 1900.
    pub(crate) fn to_1900(self, serial: i64) -> i64 {
        match self {
            DateSystem::Date1900 => serial,
            DateSystem::Date1904 if serial < 0 => serial,
            DateSystem::Date1904 => serial.saturating_add(FIRST_1904_DAY_IN_1900),
        }
    }

    // Excel has no time either past 31 December 9999.
    pub(crate) fn is_past_last_day(self, day: i64) -> bool {
        self.to_1900(day) > i64::from(MAXIMUM_DATE_SERIAL_NUMBER)
    }

    // The serials of 1 January of the system's first year to 31 December 9999.
    pub(crate) fn serial_range(self) -> std::ops::RangeInclusive<f64> {
        match self {
            DateSystem::Date1900 => {
                f64::from(MINIMUM_DATE_SERIAL_NUMBER)..=f64::from(MAXIMUM_DATE_SERIAL_NUMBER)
            }
            DateSystem::Date1904 => {
                0.0..=(i64::from(MAXIMUM_DATE_SERIAL_NUMBER) - FIRST_1904_DAY_IN_1900) as f64
            }
        }
    }

    // `None` for a day the 1904 system cannot hold, before 1 January 1904.
    pub(crate) fn from_1900(self, serial: i64) -> Option<i64> {
        match self {
            DateSystem::Date1900 => Some(serial),
            DateSystem::Date1904 => {
                (serial >= FIRST_1904_DAY_IN_1900).then_some(serial - FIRST_1904_DAY_IN_1900)
            }
        }
    }
}

// Excel counts a fictitious 29 February 1900 as serial 60, so every earlier date sits one
// serial lower than the days elapsed since 1899-12-30.
pub(crate) fn convert_to_serial_number(date: NaiveDate) -> i32 {
    let days = date.num_days_from_ce() - EXCEL_DATE_BASE;
    if days < 61 {
        days - 1
    } else {
        days
    }
}

fn is_date_within_range(date: NaiveDate) -> bool {
    convert_to_serial_number(date) >= MINIMUM_DATE_SERIAL_NUMBER
        && convert_to_serial_number(date) <= MAXIMUM_DATE_SERIAL_NUMBER
}

// Serials 0 and 60 are Excel labels with no real date (0 January 1900, the fictitious
// 29 February 1900), so they are errors here; the date functions that accept them go through
// `excel_serial_to_ymd` instead.
pub fn from_excel_date(days: i64) -> Result<NaiveDate, String> {
    if days < MINIMUM_DATE_SERIAL_NUMBER as i64 {
        return Err(format!(
            "Excel date must be greater than {MINIMUM_DATE_SERIAL_NUMBER}"
        ));
    };
    if days > MAXIMUM_DATE_SERIAL_NUMBER as i64 {
        return Err(format!(
            "Excel date must be less than {MAXIMUM_DATE_SERIAL_NUMBER}"
        ));
    };
    if days == 60 {
        return Err("Excel serial 60 is the fictitious 29 February 1900".to_string());
    }
    if days < 60 {
        #[allow(clippy::expect_used)]
        let dt = NaiveDate::from_ymd_opt(1899, 12, 31).expect("problem with chrono::NaiveDate");
        return Ok(dt + Duration::days(days));
    }
    #[allow(clippy::expect_used)]
    let dt = NaiveDate::from_ymd_opt(1900, 1, 1).expect("problem with chrono::NaiveDate");
    Ok(dt + Duration::days(days - 2))
}

// Excel's calendar has a 29 February 1900 (see `excel_serial_to_ymd`).
pub(crate) fn excel_days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year == 1900 => 29,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Inverse of `excel_serial_to_ymd`. Like Excel, the day is added to the serial of the first
// of the month, so (1900, 2, 29) is 60 and (1900, 1, 0) is 0.
pub(crate) fn ymd_to_excel_serial(year: i32, month: u32, day: u32) -> Option<i64> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    Some(convert_to_serial_number(first) as i64 + day as i64 - 1)
}

// Moves a (year, month, day) by whole months, clamping the day to the target month's length.
pub(crate) fn add_months_to_ymd(
    (year, month, day): (i32, u32, u32),
    months: i64,
) -> Option<(i32, u32, u32)> {
    let month_index = (year as i64 * 12 + (month as i64 - 1)).checked_add(months)?;
    let new_year = i32::try_from(month_index.div_euclid(12)).ok()?;
    let new_month = month_index.rem_euclid(12) as u32 + 1;
    Some((
        new_year,
        new_month,
        day.min(excel_days_in_month(new_year, new_month)),
    ))
}

// A tuple, not a NaiveDate, because Excel's labels include 0 January 1900 and the
// fictitious 29 February 1900 (the 1900 leap-year bug), which no real date can hold.
pub(crate) fn excel_serial_to_ymd(serial: i64) -> Option<(i32, u32, u32)> {
    if !(0..=MAXIMUM_DATE_SERIAL_NUMBER as i64).contains(&serial) {
        return None;
    }
    // Excel renders serial 0 as "0 January 1900"; DAYS360 reads it as day 0 of
    // January 1900 (not 31 December 1899), which is what makes it antisymmetric.
    if serial == 0 {
        return Some((1900, 1, 0));
    }
    // Excel's non-existent 29 February 1900 (serial 60).
    if serial == 60 {
        return Some((1900, 2, 29));
    }
    let date = if serial < 60 {
        // Below the fictional leap day Excel counts serial 1 as 1900-01-01, so
        // serial N is N days after 1899-12-31 (serial 0).
        let base = NaiveDate::from_ymd_opt(1899, 12, 31)?;
        base + Duration::days(serial)
    } else {
        // From 1900-03-01 (serial 61) onwards IronCalc's serials match Excel.
        from_excel_date(serial).ok()?
    };
    Some((date.year(), date.month(), date.day()))
}

/// Splits a serial into its day and the units of time since that day's midnight, both negative
/// for a negative serial. Excel rounds to the nearest unit first, so a time that rounds to
/// midnight belongs to the next day.
pub fn split_serial(value: f64, units_per_second: i64) -> (i64, i64) {
    let units_per_day = 86_400 * units_per_second;
    let day = value.trunc() as i64;
    let units = (value.fract() * units_per_day as f64).round() as i64;
    if units.abs() < units_per_day {
        (day, units)
    } else {
        (day.saturating_add(units.signum()), 0)
    }
}

// The day a serial falls on once rounded to the second. A negative serial has no date, however
// close to zero it is.
pub(crate) fn serial_day(value: f64) -> i64 {
    if value < 0.0 {
        value.floor() as i64
    } else {
        split_serial(value, 1).0
    }
}

// Excel names the weekday by the serial alone, so it calls 1900-01-01 (serial 1) a Sunday:
// the fictitious 29 February 1900 shifts every earlier weekday by one.
pub(crate) fn excel_serial_weekday(serial: i64) -> Option<Weekday> {
    if !(0..=MAXIMUM_DATE_SERIAL_NUMBER as i64).contains(&serial) {
        return None;
    }
    let base = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    Some((base + Duration::days(serial)).weekday())
}

pub fn date_to_serial_number(day: u32, month: u32, year: i32) -> Result<i32, String> {
    // Excel's 1900 leap-year bug: it accepts 29 February 1900 as serial 60.
    if (year, month, day) == (1900, 2, 29) {
        return Ok(60);
    }
    // Excel keeps a typed date before 1/1/1900 as text, and DATEVALUE rejects it.
    match NaiveDate::from_ymd_opt(year, month, day) {
        Some(native_date) if is_date_within_range(native_date) => {
            Ok(convert_to_serial_number(native_date))
        }
        _ => Err(DATE_OUT_OF_RANGE_MESSAGE.to_string()),
    }
}

pub fn permissive_date_to_serial_number(day: i32, month: i32, year: i32) -> Result<i32, String> {
    // Excel parses `DATE` very permissively. It allows not just for valid date values, but it
    // allows for invalid dates as well. If you for example enter `DATE(1900, 1, 32)` it will
    // return the date `1900-02-01`. Despite giving a day that is out of range it will just
    // wrap the month and year around.
    //
    // This function applies that same logic to dates. And does it in the most compatible way as
    // possible.

    let Some(mut date) = NaiveDate::from_ymd_opt(year, 1, 1) else {
        return Err(DATE_OUT_OF_RANGE_MESSAGE.to_string());
    };

    // One thing to note for example is that even if you started with a year out of range
    // but tried to increment the months so that it wraps around into within range, excel
    // would still return an error.
    //
    // I.E. DATE(0,13,-1) will return an error, despite it being equivalent to DATE(1,1,0) which
    // is within range.
    //
    // As a result, we have to run range checks as we parse the date from the biggest unit to the
    // smallest unit.
    if !is_date_within_range(date) {
        return Err(DATE_OUT_OF_RANGE_MESSAGE.to_string());
    }

    date = {
        let month_diff = month - 1;
        let abs_month = month_diff.unsigned_abs();
        if month_diff <= 0 {
            date = date - Months::new(abs_month);
        } else {
            date = date + Months::new(abs_month);
        }
        if !is_date_within_range(date) {
            return Err(DATE_OUT_OF_RANGE_MESSAGE.to_string());
        }
        date
    };

    // Excel adds the days to the serial of the first of the month, so DATE(1900, 3, 0) is the
    // fictitious 29 February 1900 (60) and DATE(1900, 1, 0) is serial 0.
    let serial = convert_to_serial_number(date) as i64 + day as i64 - 1;
    if !(0..=MAXIMUM_DATE_SERIAL_NUMBER as i64).contains(&serial) {
        return Err(DATE_OUT_OF_RANGE_MESSAGE.to_string());
    }
    Ok(serial as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd_1904(serial: i64) -> Option<(i32, u32, u32)> {
        excel_serial_to_ymd(DateSystem::Date1904.to_1900(serial))
    }

    #[test]
    fn serial_0_of_the_1904_system_is_1_january_1904() {
        assert_eq!(ymd_1904(0), Some((1904, 1, 1)));
        assert_eq!(
            excel_serial_weekday(DateSystem::Date1904.to_1900(0)),
            Some(Weekday::Fri)
        );
        assert_eq!(DateSystem::Date1904.from_1900(1_462), Some(0));
        assert_eq!(
            date_to_serial_number(1, 1, 1904)
                .ok()
                .and_then(|serial| DateSystem::Date1904.from_1900(serial as i64)),
            Some(0)
        );
    }

    #[test]
    fn the_1904_system_has_no_day_before_1_january_1904() {
        assert_eq!(DateSystem::Date1904.from_1900(1_461), None);
        assert_eq!(DateSystem::Date1904.to_1900(-1), -1);
        assert_eq!(ymd_1904(-1), None);
        assert_eq!(
            ymd_1904(MAXIMUM_DATE_SERIAL_NUMBER as i64 - FIRST_1904_DAY_IN_1900),
            Some((9999, 12, 31))
        );
        assert_eq!(
            ymd_1904(MAXIMUM_DATE_SERIAL_NUMBER as i64 - FIRST_1904_DAY_IN_1900 + 1),
            None
        );
    }

    // The fictitious 29 February 1900 is a 1900 quirk; 1904 is a real leap year.
    #[test]
    fn the_1900_leap_year_quirk_stays_in_the_1900_system() {
        assert_eq!(excel_serial_to_ymd(60), Some((1900, 2, 29)));
        assert_eq!(excel_serial_to_ymd(61), Some((1900, 3, 1)));
        assert_eq!(ymd_1904(58), Some((1904, 2, 28)));
        assert_eq!(ymd_1904(59), Some((1904, 2, 29)));
        assert_eq!(ymd_1904(60), Some((1904, 3, 1)));
        assert_eq!(DateSystem::Date1900.to_1900(60), 60);
        assert_eq!(DateSystem::Date1900.from_1900(0), Some(0));
    }

    #[test]
    fn a_1904_serial_is_the_1900_serial_of_the_same_day_minus_1462() {
        let last = MAXIMUM_DATE_SERIAL_NUMBER as i64 - FIRST_1904_DAY_IN_1900;
        for serial in (0..=last).step_by(997).chain([last]) {
            let in_1900 = DateSystem::Date1904.to_1900(serial);
            assert_eq!(in_1900, serial + 1_462);
            assert_eq!(DateSystem::Date1904.from_1900(in_1900), Some(serial));
            let (year, month, day) = ymd_1904(serial).unwrap();
            assert_eq!(ymd_to_excel_serial(year, month, day), Some(in_1900));
        }
    }

    #[test]
    fn test_permissive_date_to_serial_number() {
        assert_eq!(
            permissive_date_to_serial_number(42, 42, 2002),
            date_to_serial_number(12, 7, 2005)
        );
        assert_eq!(
            permissive_date_to_serial_number(1, 42, 2002),
            date_to_serial_number(1, 6, 2005)
        );
        assert_eq!(
            permissive_date_to_serial_number(1, 15, 2000),
            date_to_serial_number(1, 3, 2001)
        );
        assert_eq!(
            permissive_date_to_serial_number(1, 49, 2000),
            date_to_serial_number(1, 1, 2004)
        );
        assert_eq!(
            permissive_date_to_serial_number(1, 49, 2000),
            date_to_serial_number(1, 1, 2004)
        );
        assert_eq!(
            permissive_date_to_serial_number(31, 49, 2000),
            date_to_serial_number(31, 1, 2004)
        );
        assert_eq!(
            permissive_date_to_serial_number(256, 49, 2000),
            date_to_serial_number(12, 9, 2004)
        );
        assert_eq!(
            permissive_date_to_serial_number(256, 1, 2004),
            date_to_serial_number(12, 9, 2004)
        );
    }

    #[test]
    fn test_max_and_min_dates() {
        assert_eq!(
            permissive_date_to_serial_number(31, 12, 9999),
            Ok(MAXIMUM_DATE_SERIAL_NUMBER),
        );
        assert_eq!(permissive_date_to_serial_number(0, 1, 1900), Ok(0));
        assert!(permissive_date_to_serial_number(-1, 1, 1900).is_err());
        assert!(permissive_date_to_serial_number(1, 13, 9999).is_err());
    }
}
