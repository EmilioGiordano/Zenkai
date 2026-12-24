use ironcalc::base::formatter::dates::split_serial;
use zenkai_types::{CellPos, Range};

use crate::date_system::DateSystem;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeriesIn {
    Rows,
    Columns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateUnit {
    Day,
    Weekday,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeriesType {
    Linear,
    Growth,
    Date(DateUnit),
    AutoFill,
}

// Excel's Home > Fill > Series. The first cell of each row or column of `range` is its
// seed. `stop` ends each series at the last value that does not pass it; with a single
// cell along `series_in` the series runs past `range` up to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeriesRequest {
    pub range: Range,
    pub series_in: SeriesIn,
    pub kind: SeriesType,
    pub step: f64,
    pub stop: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum SeriesRefusal {
    #[error("a single cell needs a stop value")]
    StopNeeded,
    #[error("the series never reaches the stop value")]
    Unreachable,
    #[error("the first cell, {0}, is empty")]
    SeedEmpty(CellPos),
    #[error("the first cell, {cell}, holds an error ({error})")]
    SeedError { cell: CellPos, error: String },
    #[error("the first cell, {0}, does not hold a number or a date")]
    SeedText(CellPos),
    #[error("the first cell, {0}, holds a formula")]
    SeedFormula(CellPos),
    #[error("the series would change more cells than can be filled at once")]
    TooManyCells,
    #[error("the series would extend past the edge of the sheet")]
    PastSheetEdge,
    #[error("the series would run into merged cells {0}")]
    Merged(Range),
    #[error("the series would overwrite part of an array formula in {0}")]
    Array(Range),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Progression {
    pub(crate) seed: f64,
    pub(crate) kind: SeriesType,
    pub(crate) step: f64,
    pub(crate) date_system: DateSystem,
}

impl Progression {
    // Index 0 is the seed. None once the value is not a number a cell can hold or, for a
    // date, falls outside Excel's calendar.
    pub(crate) fn at(&self, index: u32) -> Option<f64> {
        let whole_steps = || (self.step.trunc() as i64).saturating_mul(i64::from(index));
        let value = match self.kind {
            SeriesType::Linear | SeriesType::AutoFill => self.seed + self.step * f64::from(index),
            SeriesType::Growth => {
                self.seed * self.step.powi(i32::try_from(index).unwrap_or(i32::MAX))
            }
            SeriesType::Date(_) if index == 0 => self.seed,
            SeriesType::Date(DateUnit::Day) => date_start(self.seed) + self.step * f64::from(index),
            SeriesType::Date(DateUnit::Weekday) => {
                add_weekdays(date_start(self.seed), whole_steps(), self.date_system)
            }
            SeriesType::Date(DateUnit::Month) => {
                add_months(date_start(self.seed), whole_steps(), self.date_system)?
            }
            SeriesType::Date(DateUnit::Year) => add_months(
                date_start(self.seed),
                whole_steps().saturating_mul(12),
                self.date_system,
            )?,
        };
        let value = rounded(value);
        let in_calendar = || (0.0..=self.date_system.last_serial()).contains(&value);
        match self.kind {
            SeriesType::Date(_) if !in_calendar() => None,
            _ if !value.is_finite() => None,
            _ => Some(value),
        }
    }
}

// Twelve decimals hide binary noise such as 0.30000000000000004, so a Stop value of 0.3
// is reached; beyond 1e15 a number has no decimals to round.
pub(crate) fn rounded(value: f64) -> f64 {
    if value.abs() < 1e15 {
        (value * 1e12).round() / 1e12
    } else {
        value
    }
}

pub(crate) fn within(value: f64, seed: f64, stop: f64) -> bool {
    if stop >= seed {
        (seed..=stop).contains(&value)
    } else {
        (stop..=seed).contains(&value)
    }
}

// Excel counts a date series from the day the seed shows, which is the next one for a time that
// rounds up to midnight. Any other seed keeps its time of day.
fn date_start(seed: f64) -> f64 {
    let day = split_serial(seed, 1).0 as f64;
    if seed >= 0.0 && day > seed { day } else { seed }
}

// Excel names a weekday by the serial alone (0 is Sunday), fictitious 29 February 1900
// included.
fn weekday(day: i64, date_system: DateSystem) -> i64 {
    match date_system {
        DateSystem::Date1900 => (day + 6).rem_euclid(7),
        DateSystem::Date1904 => (day + 5).rem_euclid(7),
    }
}

fn is_weekend(day: i64, date_system: DateSystem) -> bool {
    matches!(weekday(day, date_system), 0 | 6)
}

// A weekend seed counts from the weekday next to it, as Excel's Weekday series steps from
// a Saturday to Monday.
fn add_weekdays(serial: f64, count: i64, date_system: DateSystem) -> f64 {
    let time = serial - serial.floor();
    let mut day = serial.floor() as i64;
    let forward = count >= 0;
    let mut left = count.unsigned_abs();
    if left == 0 {
        return serial;
    }
    while is_weekend(day, date_system) {
        day += if forward { -1 } else { 1 };
    }
    let weeks = (left / 5) as i64;
    day += if forward { weeks * 7 } else { -weeks * 7 };
    left %= 5;
    while left > 0 {
        day += if forward { 1 } else { -1 };
        if !is_weekend(day, date_system) {
            left -= 1;
        }
    }
    day as f64 + time
}

// The day is cut to the end of a short month, as EDATE does: 31 January gives 28 February,
// then 31 March.
fn add_months(serial: f64, months: i64, date_system: DateSystem) -> Option<f64> {
    let time = serial - serial.floor();
    let (year, month, day) = serial_to_ymd(serial.floor() as i64, date_system)?;
    let index = (year * 12 + i64::from(month) - 1).checked_add(months)?;
    let (year, month) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    let day = day.min(days_in_month(year, month, date_system));
    Some(ymd_to_serial(year, month, day, date_system)? as f64 + time)
}

// Excel's 1900 calendar has a 29 February 1900; the 1904 one does not reach that year.
fn days_in_month(year: i64, month: u32, date_system: DateSystem) -> u32 {
    let leap = (year % 4 == 0 && year % 100 != 0)
        || year % 400 == 0
        || (year == 1900 && date_system == DateSystem::Date1900);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day_of_year =
        (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u32;
    let month = (if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    }) as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

// Serial 0 is "0 January 1900" and serial 60 the fictitious 29 February 1900 in the 1900
// system; both are kept so a month added to them lands where Excel's EDATE puts it.
fn serial_to_ymd(serial: i64, date_system: DateSystem) -> Option<(i64, u32, u32)> {
    match date_system {
        DateSystem::Date1900 => match serial {
            i64::MIN..=-1 => None,
            0 => Some((1900, 1, 0)),
            1..=59 => Some(civil_from_days(days_from_civil(1899, 12, 31) + serial)),
            60 => Some((1900, 2, 29)),
            _ => Some(civil_from_days(days_from_civil(1899, 12, 30) + serial)),
        },
        DateSystem::Date1904 => {
            (serial >= 0).then(|| civil_from_days(days_from_civil(1904, 1, 1) + serial))
        }
    }
}

// The day is added to the serial of the first of the month, so (1900, 2, 29) is 60 in the
// 1900 system, as in Excel.
pub(crate) fn ymd_to_serial(
    year: i64,
    month: u32,
    day: u32,
    date_system: DateSystem,
) -> Option<i64> {
    let first = days_from_civil(year, month, 1);
    let serial_of_first = match date_system {
        DateSystem::Date1900 if first >= days_from_civil(1900, 3, 1) => {
            first - days_from_civil(1899, 12, 30)
        }
        DateSystem::Date1900 => first - days_from_civil(1899, 12, 31),
        DateSystem::Date1904 => first - days_from_civil(1904, 1, 1),
    };
    let serial = serial_of_first + i64::from(day) - 1;
    (serial >= 0).then_some(serial)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM: DateSystem = DateSystem::Date1900;

    fn serial(year: i64, month: u32, day: u32) -> f64 {
        ymd_to_serial(year, month, day, SYSTEM).unwrap() as f64
    }

    fn progression(seed: f64, kind: SeriesType, step: f64) -> Progression {
        Progression {
            seed,
            kind,
            step,
            date_system: SYSTEM,
        }
    }

    fn values(progression: Progression, count: u32) -> Vec<f64> {
        (0..count)
            .map(|index| progression.at(index).unwrap())
            .collect()
    }

    fn dates(progression: Progression, count: u32) -> Vec<(i64, u32, u32)> {
        (0..count)
            .map(|index| serial_to_ymd(progression.at(index).unwrap() as i64, SYSTEM).unwrap())
            .collect()
    }

    #[test]
    fn serials_match_excel_on_known_dates() {
        assert_eq!(serial(2026, 1, 15), 46_037.0);
        assert_eq!(serial(1900, 1, 1), 1.0);
        assert_eq!(serial(1900, 2, 28), 59.0);
        assert_eq!(serial(1900, 3, 1), 61.0);
        assert_eq!(serial(9999, 12, 31), SYSTEM.last_serial());
        assert_eq!(ymd_to_serial(1904, 1, 2, DateSystem::Date1904), Some(1));
        for serial in [1, 59, 61, 46_037, 2_958_465] {
            let (y, m, d) = serial_to_ymd(serial, SYSTEM).unwrap();
            assert_eq!(ymd_to_serial(y, m, d, SYSTEM), Some(serial));
        }
    }

    // Excel's 1900 calendar has a 29 February 1900; replicated deliberately.
    #[test]
    fn serial_60_is_the_fictitious_29_february_1900() {
        assert_eq!(serial_to_ymd(60, SYSTEM), Some((1900, 2, 29)));
        assert_eq!(ymd_to_serial(1900, 2, 29, SYSTEM), Some(60));
    }

    // Filled by Excel 2021; the seed keeps its value.
    #[test]
    fn a_seed_just_before_midnight_starts_from_the_next_day() {
        let (friday, month_end) = (44_729.999_996, 44_620.999_996);
        for (seed, unit, filled) in [
            (friday, DateUnit::Weekday, [44_732.0, 44_733.0, 44_734.0]),
            (month_end, DateUnit::Day, [44_622.0, 44_623.0, 44_624.0]),
            (month_end, DateUnit::Month, [44_652.0, 44_682.0, 44_713.0]),
            (month_end, DateUnit::Year, [44_986.0, 45_352.0, 45_717.0]),
        ] {
            let series = values(progression(seed, SeriesType::Date(unit), 1.0), 4);
            assert_eq!(series[0], seed, "{unit:?}");
            assert_eq!(series[1..], filled, "{unit:?}");
        }
    }

    #[test]
    fn a_seed_with_a_time_of_day_keeps_it() {
        for (unit, second) in [
            (DateUnit::Day, 44_621.5),
            (DateUnit::Weekday, 44_621.5),
            (DateUnit::Month, 44_648.5),
            (DateUnit::Year, 44_985.5),
        ] {
            let series = values(progression(44_620.5, SeriesType::Date(unit), 1.0), 2);
            assert_eq!(series, [44_620.5, second], "{unit:?}");
        }
    }

    #[test]
    fn linear_adds_the_step() {
        assert_eq!(
            values(progression(1.0, SeriesType::Linear, 2.0), 6),
            [1.0, 3.0, 5.0, 7.0, 9.0, 11.0]
        );
        assert_eq!(
            values(progression(10.0, SeriesType::Linear, -2.5), 5),
            [10.0, 7.5, 5.0, 2.5, 0.0]
        );
        assert_eq!(progression(0.0, SeriesType::Linear, 0.1).at(3), Some(0.3));
    }

    #[test]
    fn growth_multiplies_by_the_step() {
        assert_eq!(
            values(progression(2.0, SeriesType::Growth, 3.0), 6),
            [2.0, 6.0, 18.0, 54.0, 162.0, 486.0]
        );
        assert_eq!(
            values(progression(80.0, SeriesType::Growth, 0.5), 5),
            [80.0, 40.0, 20.0, 10.0, 5.0]
        );
    }

    #[test]
    fn growth_past_what_a_number_holds_ends_the_series() {
        assert_eq!(progression(1e300, SeriesType::Growth, 1e10).at(1), None);
    }

    #[test]
    fn day_adds_days_and_keeps_the_time() {
        let seed = serial(2026, 1, 15) + 0.25;
        let day = progression(seed, SeriesType::Date(DateUnit::Day), 7.0);
        assert_eq!(day.at(4), Some(serial(2026, 2, 12) + 0.25));
    }

    #[test]
    fn weekday_skips_saturday_and_sunday() {
        let seed = serial(2026, 1, 15);
        let weekday = progression(seed, SeriesType::Date(DateUnit::Weekday), 1.0);
        assert_eq!(
            dates(weekday, 5),
            [
                (2026, 1, 15),
                (2026, 1, 16),
                (2026, 1, 19),
                (2026, 1, 20),
                (2026, 1, 21)
            ]
        );
        let back = progression(
            serial(2026, 1, 19),
            SeriesType::Date(DateUnit::Weekday),
            -1.0,
        );
        assert_eq!(
            dates(back, 3),
            [(2026, 1, 19), (2026, 1, 16), (2026, 1, 15)]
        );
        let weeks = progression(seed, SeriesType::Date(DateUnit::Weekday), 5.0);
        assert_eq!(dates(weeks, 2)[1], (2026, 1, 22));
    }

    #[test]
    fn weekday_from_a_saturday_steps_to_monday() {
        let saturday = serial(2026, 1, 17);
        let weekday = progression(saturday, SeriesType::Date(DateUnit::Weekday), 1.0);
        assert_eq!(dates(weekday, 2), [(2026, 1, 17), (2026, 1, 19)]);
    }

    // Pins today's truncation; Excel's handling is listed under To confirm in
    // docs/design/fill-series/README.md.
    #[test]
    fn weekday_month_and_year_drop_the_fraction_of_a_step() {
        let seed = serial(2026, 1, 15);
        let date = |unit, step| progression(seed, SeriesType::Date(unit), step);
        assert_eq!(dates(date(DateUnit::Weekday, 1.9), 3)[2], (2026, 1, 19));
        assert_eq!(dates(date(DateUnit::Weekday, -1.9), 2)[1], (2026, 1, 14));
        assert_eq!(date(DateUnit::Weekday, 0.5).at(3), Some(seed));
        assert_eq!(dates(date(DateUnit::Month, 1.5), 2)[1], (2026, 2, 15));
        assert_eq!(dates(date(DateUnit::Year, 2.7), 2)[1], (2028, 1, 15));
    }

    #[test]
    fn month_keeps_the_day_and_clamps_the_31st_as_edate() {
        let month = progression(serial(2026, 1, 31), SeriesType::Date(DateUnit::Month), 1.0);
        assert_eq!(
            dates(month, 5),
            [
                (2026, 1, 31),
                (2026, 2, 28),
                (2026, 3, 31),
                (2026, 4, 30),
                (2026, 5, 31)
            ]
        );
        let leap = progression(serial(2024, 1, 31), SeriesType::Date(DateUnit::Month), 1.0);
        assert_eq!(dates(leap, 2)[1], (2024, 2, 29));
        let back = progression(serial(2026, 3, 31), SeriesType::Date(DateUnit::Month), -1.0);
        assert_eq!(dates(back, 2)[1], (2026, 2, 28));
    }

    #[test]
    fn year_clamps_29_february_to_the_28th() {
        let year = progression(serial(2024, 2, 29), SeriesType::Date(DateUnit::Year), 1.0);
        assert_eq!(
            dates(year, 5),
            [
                (2024, 2, 29),
                (2025, 2, 28),
                (2026, 2, 28),
                (2027, 2, 28),
                (2028, 2, 29)
            ]
        );
    }

    #[test]
    fn month_and_year_from_the_15th() {
        let seed = serial(2026, 1, 15);
        let month = progression(seed, SeriesType::Date(DateUnit::Month), 1.0);
        assert_eq!(dates(month, 3)[2], (2026, 3, 15));
        let year = progression(seed, SeriesType::Date(DateUnit::Year), 1.0);
        assert_eq!(dates(year, 5)[4], (2030, 1, 15));
    }

    #[test]
    fn a_date_past_9999_or_before_1900_ends_the_series() {
        let last = progression(SYSTEM.last_serial(), SeriesType::Date(DateUnit::Day), 1.0);
        assert_eq!(last.at(1), None);
        let first = progression(1.0, SeriesType::Date(DateUnit::Month), -1.0);
        assert_eq!(first.at(1), None);
    }

    #[test]
    fn the_1904_system_counts_from_1904() {
        let month = Progression {
            seed: 0.0,
            kind: SeriesType::Date(DateUnit::Month),
            step: 1.0,
            date_system: DateSystem::Date1904,
        };
        assert_eq!(month.at(1), Some(31.0));
        assert_eq!(weekday(0, DateSystem::Date1904), 5);
    }

    #[test]
    fn within_counts_both_ends_in_either_direction() {
        assert!(within(5.0, 1.0, 5.0));
        assert!(!within(5.5, 1.0, 5.0));
        assert!(within(0.0, 10.0, 0.0));
        assert!(!within(11.0, 10.0, 0.0));
    }
}
