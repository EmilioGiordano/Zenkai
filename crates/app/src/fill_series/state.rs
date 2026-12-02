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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldError {
    Step,
    Stop(StopError),
}

fn order_of(language: Language) -> DateOrder {
    match language {
        Language::English => DateOrder::MonthFirst,
        Language::Spanish => DateOrder::DayFirst,
    }
}

// A blank Step value is 1, as in Excel; anything else must parse.
fn parse_step(text: &str, language: Language) -> Option<f64> {
    if text.trim().is_empty() {
        return Some(1.0);
    }
    number_of(text, Separator::of(language))
}

// A blank Stop value is no limit. A date series reads a date the way a cell
// reads typed text; other series read a number.
fn parse_stop(text: &str, kind: Kind, language: Language) -> Result<Option<f64>, StopError> {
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

// AutoFill ignores both fields, so text typed before switching to it is never checked.
pub fn parse_fields(
    step: &str,
    stop: &str,
    kind: Kind,
    language: Language,
) -> Result<(f64, Option<f64>), FieldError> {
    if kind == Kind::AutoFill {
        return Ok((1.0, None));
    }
    let step = parse_step(step, language).ok_or(FieldError::Step)?;
    let stop = parse_stop(stop, kind, language).map_err(FieldError::Stop)?;
    Ok((step, stop))
}

// Arrow keys stop at the ends of a radio group.
pub fn stepped<T: Copy + PartialEq>(order: &[T], current: T, delta: i8) -> T {
    let Some(at) = order.iter().position(|item| *item == current) else {
        return current;
    };
    let last = order.len().saturating_sub(1);
    let next = at.saturating_add_signed(isize::from(delta)).min(last);
    order.get(next).copied().unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx};

    use super::{Axis, FieldError, Kind, StopError, Unit, parse_fields, stepped};

    fn at(row: i64, col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
    }

    #[test]
    fn one_row_of_several_cells_runs_the_series_in_rows() {
        assert_eq!(Axis::of(Range::new(at(0, 0), at(0, 3))), Axis::Rows);
        assert_eq!(Axis::of(Range::new(at(0, 0), at(3, 0))), Axis::Columns);
        assert_eq!(Axis::of(Range::new(at(0, 0), at(3, 3))), Axis::Columns);
        assert_eq!(Axis::of(Range::single(at(0, 0))), Axis::Columns);
    }

    #[test]
    fn a_blank_step_is_one_and_a_blank_stop_is_no_limit() {
        let fields = parse_fields("", "  ", Kind::Linear, Language::English);
        assert_eq!(fields, Ok((1.0, None)));
    }

    #[test]
    fn numbers_are_read_in_the_interface_language() {
        let english = parse_fields("1.5", "10", Kind::Linear, Language::English);
        assert_eq!(english, Ok((1.5, Some(10.0))));
        let spanish = parse_fields("1,5", "10", Kind::Growth, Language::Spanish);
        assert_eq!(spanish, Ok((1.5, Some(10.0))));
        let foreign = parse_fields("1,5", "", Kind::Linear, Language::English);
        assert_eq!(foreign, Err(FieldError::Step));
    }

    #[test]
    fn a_bad_stop_names_a_number_or_a_date() {
        let number = parse_fields("1", "abc", Kind::Linear, Language::English);
        assert_eq!(number, Err(FieldError::Stop(StopError::NotNumber)));
        let date = parse_fields("1", "abc", Kind::Date, Language::English);
        assert_eq!(date, Err(FieldError::Stop(StopError::NotDate)));
    }

    #[test]
    fn a_date_stop_follows_the_language_order() {
        let english = parse_fields("1", "2/12/2026", Kind::Date, Language::English);
        let spanish = parse_fields("1", "2/12/2026", Kind::Date, Language::Spanish);
        assert_ne!(english, spanish);
        assert!(english.is_ok() && spanish.is_ok());
    }

    #[test]
    fn auto_fill_ignores_the_fields_it_does_not_use() {
        let fields = parse_fields("abc", "xyz", Kind::AutoFill, Language::English);
        assert_eq!(fields, Ok((1.0, None)));
    }

    #[test]
    fn arrow_keys_stop_at_the_ends_of_a_group() {
        let kinds = [Kind::Linear, Kind::Growth, Kind::Date, Kind::AutoFill];
        assert_eq!(stepped(&kinds, Kind::Linear, -1), Kind::Linear);
        assert_eq!(stepped(&kinds, Kind::Linear, 1), Kind::Growth);
        assert_eq!(stepped(&kinds, Kind::AutoFill, 1), Kind::AutoFill);
        let units = [Unit::Day, Unit::Weekday, Unit::Month, Unit::Year];
        assert_eq!(stepped(&units, Unit::Month, 1), Unit::Year);
        assert_eq!(stepped(&units, Unit::Month, -1), Unit::Weekday);
    }
}
