use std::fmt;

use crate::Rgb;

// Excel's font box holds at most 31 characters, the longest typeface name Windows can name.
pub const MAX_FONT_NAME_CHARS: usize = 31;

// Excel's font sizes run from 1 to 409 points in steps of half a point; kept in half points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontSize(u16);

impl FontSize {
    pub const MIN: FontSize = FontSize(2);
    pub const MAX: FontSize = FontSize(818);

    // A size the user chose: whole or half points inside Excel's range, nothing else.
    pub fn from_points(points: f64) -> Option<FontSize> {
        let half_points = points * 2.0;
        let range = f64::from(Self::MIN.0)..=f64::from(Self::MAX.0);
        (half_points.fract() == 0.0 && range.contains(&half_points))
            .then_some(FontSize(half_points as u16))
    }

    pub fn from_whole_points(points: u16) -> FontSize {
        FontSize(points.saturating_mul(2).clamp(Self::MIN.0, Self::MAX.0))
    }

    // A size read from a file, which may hold any number: the nearest one Excel allows.
    pub fn nearest(points: f64) -> FontSize {
        // The cast saturates, and reads NaN as 0.
        let half_points = (points * 2.0).round() as u16;
        FontSize(half_points.clamp(Self::MIN.0, Self::MAX.0))
    }

    pub fn half_points(self) -> u16 {
        self.0
    }

    pub fn points(self) -> f64 {
        f64::from(self.0) / 2.0
    }
}

impl fmt::Display for FontSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole = self.0 / 2;
        if self.0.is_multiple_of(2) {
            write!(f, "{whole}")
        } else {
            write!(f, "{whole}.5")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontName(String);

impl FontName {
    pub fn new(name: &str) -> Option<FontName> {
        let name = name.trim();
        let chars = name.chars().count();
        let valid =
            (1..=MAX_FONT_NAME_CHARS).contains(&chars) && !name.chars().any(char::is_control);
        valid.then(|| FontName(name.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Excel's underline kinds; Format Cells and the toolbar set only single or none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    SingleAccounting,
    DoubleAccounting,
}

// What one setting is across a selection: the same value in every cell, or not.
#[derive(Clone, Debug, PartialEq)]
pub enum Uniform<T> {
    Same(T),
    Mixed,
}

impl<T: PartialEq> Uniform<T> {
    pub fn with(self, value: T) -> Uniform<T> {
        match self {
            Uniform::Same(seen) if seen == value => Uniform::Same(seen),
            _ => Uniform::Mixed,
        }
    }

    pub fn map<U>(self, convert: impl FnOnce(T) -> U) -> Uniform<U> {
        match self {
            Uniform::Same(value) => Uniform::Same(convert(value)),
            Uniform::Mixed => Uniform::Mixed,
        }
    }
}

// The font settings of a selection, for Format Cells to open with.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSummary {
    pub name: Uniform<String>,
    pub size: Uniform<FontSize>,
    pub bold: Uniform<bool>,
    pub italic: Uniform<bool>,
    pub underline: Uniform<Underline>,
    pub strike: Uniform<bool>,
    pub color: Uniform<Option<Rgb>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_take_whole_and_half_points_inside_excels_range() {
        assert_eq!(FontSize::from_points(10.5).unwrap().half_points(), 21);
        assert_eq!(FontSize::from_points(1.0), Some(FontSize::MIN));
        assert_eq!(FontSize::from_points(409.0), Some(FontSize::MAX));
        for refused in [0.5, 409.5, 10.25, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(FontSize::from_points(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_size_from_a_file_reads_as_the_nearest_allowed() {
        assert_eq!(FontSize::nearest(10.3).points(), 10.5);
        assert_eq!(FontSize::nearest(0.1), FontSize::MIN);
        assert_eq!(FontSize::nearest(1e300), FontSize::MAX);
        assert_eq!(FontSize::nearest(f64::NAN), FontSize::MIN);
    }

    #[test]
    fn whole_point_sizes_keep_the_clamp_of_the_toolbar() {
        assert_eq!(FontSize::from_whole_points(14).points(), 14.0);
        assert_eq!(FontSize::from_whole_points(0), FontSize::MIN);
        assert_eq!(FontSize::from_whole_points(u16::MAX), FontSize::MAX);
    }

    #[test]
    fn sizes_show_as_excel_writes_them() {
        assert_eq!(FontSize::from_whole_points(11).to_string(), "11");
        assert_eq!(FontSize::from_points(10.5).unwrap().to_string(), "10.5");
        assert_eq!(FontSize::MIN.to_string(), "1");
    }

    #[test]
    fn font_names_are_trimmed_and_bounded() {
        assert_eq!(FontName::new("  Arial ").unwrap().as_str(), "Arial");
        let longest = "a".repeat(MAX_FONT_NAME_CHARS);
        assert!(FontName::new(&longest).is_some());
        for refused in [
            String::new(),
            "   ".to_string(),
            "a".repeat(MAX_FONT_NAME_CHARS + 1),
            "Ari\nal".to_string(),
        ] {
            assert_eq!(FontName::new(&refused), None, "{refused:?}");
        }
    }

    #[test]
    fn a_setting_is_mixed_once_two_values_differ() {
        let same = Uniform::Same(1).with(1).with(1);
        assert_eq!(same, Uniform::Same(1));
        assert_eq!(Uniform::Same(1).with(2).with(1), Uniform::Mixed);
        assert_eq!(Uniform::<i32>::Mixed.map(|n| n + 1), Uniform::Mixed);
    }
}
