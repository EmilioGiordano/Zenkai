// The dates and times a fill continues: a lone date by the day, with or without a time, a lone
// time by the hour, and two or more by the trend between them.

use zenkai_types::CellView;

use crate::date_time_text::Moment;
use crate::workbook::{Trend, is_date_format};

const DAY_MILLISECONDS: f64 = 86_400_000.0;
const HOUR: f64 = 1.0 / 24.0;
// The noise of a double holding any date and time, far finer than the part of a second a cell
// can be told apart by.
const NOISE_MILLISECONDS: f64 = 0.01;
// Past 2^53 a double skips whole milliseconds.
const MAX_MILLISECONDS: f64 = 9_007_199_254_740_992.0;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Moments {
    WholeDays { trend: Trend, last_serial: f64 },
    DatesWithTimes { trend: Trend, last_serial: f64 },
    Times(Trend),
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
            return Some(Moments::Times(Trend::fit_or_step(&values, HOUR)));
        }
        // Excel dates run from serial 0 to the serial of 9999-12-31.
        let are_dates = values
            .iter()
            .all(|serial| (0.0..=last_serial).contains(serial));
        let trend = Trend::fit_or_step(&values, 1.0);
        are_dates.then(|| {
            if values.iter().all(|serial| serial.fract() == 0.0) {
                Moments::WholeDays { trend, last_serial }
            } else {
                Moments::DatesWithTimes { trend, last_serial }
            }
        })
    }

    pub(crate) fn at(self, step: f64) -> f64 {
        match self {
            Moments::WholeDays { trend, last_serial } => {
                trend.at(step).round().clamp(0.0, last_serial)
            }
            Moments::DatesWithTimes { trend, last_serial } => {
                without_noise(trend.at(step)).clamp(0.0, last_serial)
            }
            Moments::Times(trend) => not_before_midnight(without_noise(trend.at(step))),
        }
    }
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

// Excel wraps a time that a fill takes below zero, but lets one go past 1; deliberate.
fn not_before_midnight(time: f64) -> f64 {
    if time < 0.0 {
        without_noise(time - time.floor())
    } else {
        time
    }
}

// The number that typing the date and the time gives, so that both are equal in a formula.
fn without_noise(value: f64) -> f64 {
    let total = value * DAY_MILLISECONDS;
    let milliseconds = total.round();
    if total.abs() > MAX_MILLISECONDS || (total - milliseconds).abs() > NOISE_MILLISECONDS {
        return value;
    }
    let day = (milliseconds / DAY_MILLISECONDS).floor();
    day + (milliseconds - day * DAY_MILLISECONDS) / DAY_MILLISECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_of_a_step_goes_and_a_finer_time_stays() {
        assert_eq!(
            without_noise(1_410.0 / 1_440.0 + HOUR),
            1.0 + 30.0 / 1_440.0
        );
        assert_eq!(without_noise(46_087.437_5), 46_087.437_5);
        let finer = 0.4375 + 0.4 / DAY_MILLISECONDS;
        assert_eq!(without_noise(finer), finer);
        assert_eq!(without_noise(f64::MAX), f64::MAX);
    }

    #[test]
    fn only_a_time_below_zero_wraps() {
        assert_eq!(not_before_midnight(-0.25), 0.75);
        assert_eq!(not_before_midnight(-1.0), 0.0);
        assert_eq!(not_before_midnight(-2.25), 0.75);
        assert_eq!(not_before_midnight(0.0), 0.0);
        assert_eq!(not_before_midnight(1.25), 1.25);
    }
}
