use zenkai_engine::{DateUnit, SeriesIn, SeriesType};
use zenkai_formats::{DateOrder, date_serial};
use zenkai_types::{Language, Range};

use crate::goal_seek::number_of;
use crate::line_size::Separator;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Rows,
    Columns,
}

impl Axis {
    pub fn of(range: Range) -> Axis {
        if range.rows() == 1 && range.cols() > 1 {
            Axis::Rows
        } else {
            Axis::Columns
        }
    }

    pub fn engine(self) -> SeriesIn {
        match self {
            Axis::Rows => SeriesIn::Rows,
            Axis::Columns => SeriesIn::Columns,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Linear,
    Growth,
    Date,
    AutoFill,
}

impl Kind {
    // A checkbox-free dialog: Trend is out of scope, so AutoFill stays as the
    // existing drag behaviour at no new engine cost.
    pub fn engine(self, unit: Unit) -> SeriesType {
        match self {
            Kind::Linear => SeriesType::Linear,
            Kind::Growth => SeriesType::Growth,
            Kind::Date => SeriesType::Date(unit.engine()),
            Kind::AutoFill => SeriesType::AutoFill,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Day,
    Weekday,
    Month,
    Year,
}

impl Unit {
    pub fn engine(self) -> DateUnit {
        match self {
            Unit::Day => DateUnit::Day,
            Unit::Weekday => DateUnit::Weekday,
            Unit::Month => DateUnit::Month,
            Unit::Year => DateUnit::Year,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    Axis,
    Kind,
    Step,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopError {
    NotNumber,
    NotDate,
}

fn order_of(language: Language) -> DateOrder {
    match language {
        Language::English => DateOrder::MonthFirst,
        Language::Spanish => DateOrder::DayFirst,
    }
}

// A blank Step value is 1, as in Excel; anything else must parse.
pub fn parse_step(text: &str, language: Language) -> Option<f64> {
    if text.trim().is_empty() {
        return Some(1.0);
    }
    number_of(text, Separator::of(language))
}

// A blank Stop value is no limit. A date series reads a date the way a cell
// reads typed text; other series read a number.
pub fn parse_stop(text: &str, kind: Kind, language: Language) -> Result<Option<f64>, StopError> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    if kind == Kind::Date {
        return date_serial(text.trim(), order_of(language))
            .map(Some)
            .ok_or(StopError::NotDate);
    }
    number_of(text, Separator::of(language))
        .map(Some)
        .ok_or(StopError::NotNumber)
}
