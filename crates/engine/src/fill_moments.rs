// The dates and times a fill continues: a lone date by the day, with or without a time, a lone
// time by the hour, and two or more by the trend between them.

use zenkai_types::CellView;

use crate::date_time_text::Moment;
use crate::workbook::{Trend, is_date_format};

const DAY_MILLISECONDS: f64 = 86_400_000.0;
const HOUR_MILLISECONDS: f64 = 3_600_000.0;
// The noise of a double holding any date and time, far finer than the part of a second a cell
// can be told apart by.
const NOISE_MILLISECONDS: f64 = 0.01;
// Past 2^53 a double skips whole milliseconds.
const MAX_MILLISECONDS: f64 = 9_007_199_254_740_992.0;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Moments {
    WholeDays {
        trend: Trend,
        last_serial: f64,
    },
    DatesWithTimes {
        trend: ClockTrend,
        last_serial: f64,
    },
    Times {
        trend: ClockTrend,
        below: BelowMidnight,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum BelowMidnight {
    // Excel wraps a time that a fill takes below zero, but lets one go past 1; deliberate.
    Wraps,
    // For a time that a file already holds below zero.
    GoesOn,
}

impl Moments {
    // `None` unless every cell shows a date, or every cell shows a time.
    pub(crate) fn of(cells: &[&CellView], last_serial: f64) -> Option<Moments> {
        let moment = moment_of(cells.first()?)?;
        let values = cells
            .iter()
            .map(|view| view.number.filter(|_| moment_of(view) == Some(moment)))
            .collect::<Option<Vec<f64>>>()?;
        if moment == Moment::Time {
            let below = if values.iter().all(|time| *time >= 0.0) {
                BelowMidnight::Wraps
            } else {
                BelowMidnight::GoesOn
            };
            let trend = ClockTrend::of(&values, HOUR_MILLISECONDS)?;
            return Some(Moments::Times { trend, below });
        }
        // Excel dates run from serial 0 to the serial of 9999-12-31.
        if !values
            .iter()
            .all(|serial| (0.0..=last_serial).contains(serial))
        {
            return None;
        }
        if values.iter().all(|serial| serial.fract() == 0.0) {
            let trend = Trend::fit_or_step(&values, 1.0);
            return Some(Moments::WholeDays { trend, last_serial });
        }
        let trend = ClockTrend::of(&values, DAY_MILLISECONDS)?;
        Some(Moments::DatesWithTimes { trend, last_serial })
    }

    pub(crate) fn at(self, step: f64) -> f64 {
        match self {
            Moments::WholeDays { trend, last_serial } => {
                trend.at(step).round().clamp(0.0, last_serial)
            }
            Moments::DatesWithTimes { trend, last_serial } => {
                days(trend.at(step)).clamp(0.0, last_serial)
            }
            Moments::Times { trend, below } => {
                let milliseconds = trend.at(step);
                match below {
                    BelowMidnight::Wraps if milliseconds < 0.0 => {
                        days(milliseconds.rem_euclid(DAY_MILLISECONDS))
                    }
                    BelowMidnight::Wraps | BelowMidnight::GoesOn => days(milliseconds),
                }
            }
        }
    }
}

// A trend in milliseconds counted from the first value: in days its slope is seldom exact, and
// the error would grow with every step.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClockTrend {
    first: f64,
    since_first: Trend,
}

impl ClockTrend {
    // `None` for a value too far for its milliseconds to be told apart.
    fn of(values: &[f64], lone_step: f64) -> Option<ClockTrend> {
        let milliseconds: Vec<f64> = values
            .iter()
            .map(|value| without_noise(value * DAY_MILLISECONDS))
            .collect();
        if milliseconds
            .iter()
            .any(|value| value.abs() > MAX_MILLISECONDS)
        {
            return None;
        }
        let first = *milliseconds.first()?;
        let since_first: Vec<f64> = milliseconds.iter().map(|value| value - first).collect();
        Some(ClockTrend {
            first,
            since_first: Trend::fit_or_step(&since_first, lone_step),
        })
    }

    fn at(self, step: f64) -> f64 {
        without_noise(self.first + self.since_first.at(step))
    }
}

fn without_noise(milliseconds: f64) -> f64 {
    let whole = milliseconds.round();
    if (milliseconds - whole).abs() > NOISE_MILLISECONDS {
        milliseconds
    } else {
        whole
    }
}

// The number that typing the date and the time gives, so that both are equal in a formula.
fn days(milliseconds: f64) -> f64 {
    let day = (milliseconds / DAY_MILLISECONDS).floor();
    day + (milliseconds - day * DAY_MILLISECONDS) / DAY_MILLISECONDS
}

pub(crate) fn is_moment(view: &CellView) -> bool {
    moment_of(view).is_some()
}

fn moment_of(view: &CellView) -> Option<Moment> {
    let code = &view.style.num_fmt;
    if is_date_format(code) {
        Some(Moment::Date)
    } else {
        Moment::of_code(code)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn trend(values: &[f64]) -> ClockTrend {
        ClockTrend::of(values, HOUR_MILLISECONDS).unwrap()
    }

    #[test]
    fn a_step_down_a_whole_column_has_no_error() {
        let quarters = trend(&[46_086.437_5, 46_086.0 + 645.0 / 1_440.0]);
        for step in [1_u32, 48, 48_123, 1_048_575] {
            let minutes = 630 + 15 * step;
            let typed = f64::from(46_086 + minutes / 1_440) + f64::from(minutes % 1_440) / 1_440.0;
            assert_eq!(days(quarters.at(f64::from(step))), typed, "{step}");
        }
    }

    #[test]
    fn a_time_finer_than_a_millisecond_stays() {
        let finer = 0.437_5 + 0.4 / DAY_MILLISECONDS;
        let filled = days(trend(&[finer]).at(1.0));
        assert!((filled - finer - 1.0 / 24.0).abs() < 1e-12, "{filled}");
    }

    #[test]
    fn a_time_too_far_to_count_its_milliseconds_has_no_trend() {
        assert!(ClockTrend::of(&[1e9], HOUR_MILLISECONDS).is_none());
        assert!(ClockTrend::of(&[f64::MAX], HOUR_MILLISECONDS).is_none());
        let largest = MAX_MILLISECONDS / DAY_MILLISECONDS;
        assert!(ClockTrend::of(&[largest], HOUR_MILLISECONDS).is_some());
    }

    #[test]
    fn a_time_that_goes_below_zero_wraps_once_or_many_times() {
        let moments = Moments::Times {
            trend: trend(&[0.25, -0.25 + 0.5 / 24.0]),
            below: BelowMidnight::Wraps,
        };
        for step in 1..10 {
            let time = moments.at(f64::from(step));
            assert!((0.0..1.0).contains(&time), "{step}: {time}");
        }
    }
}
