use zenkai_i18n::t;
use zenkai_types::{FontName, FontSize, FontSummary, Rgb, StyleChange, Underline, Uniform};

// The sizes Excel's list offers, and the ones Up and Down step through.
pub(crate) const STANDARD_SIZES: [u16; 16] =
    [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];

// What OK refuses: a size that is not a size, or a name Excel cannot hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvalidFont {
    Name,
    Size,
}

// One font setting in the dialog: what the selection had (nothing when its cells differ) and
// what the user chose. Only a setting with a choice is applied on OK.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Setting<T> {
    original: Option<T>,
    edited: Option<T>,
}

impl<T: Clone> Setting<T> {
    fn new(original: Option<T>) -> Setting<T> {
        Setting {
            original,
            edited: None,
        }
    }

    fn of(uniform: Uniform<T>) -> Setting<T> {
        Setting::new(match uniform {
            Uniform::Same(value) => Some(value),
            Uniform::Mixed => None,
        })
    }

    pub(crate) fn shown(&self) -> Option<&T> {
        self.edited.as_ref().or(self.original.as_ref())
    }

    fn is_mixed(&self) -> bool {
        self.original.is_none()
    }

    fn set(&mut self, value: T) {
        self.edited = Some(value);
    }

    fn clear(&mut self) {
        self.edited = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Check {
    Unchecked,
    Checked,
    Mixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontStyle {
    Regular,
    Italic,
    Bold,
    BoldItalic,
}

impl FontStyle {
    pub(crate) const ALL: [FontStyle; 4] = [
        FontStyle::Regular,
        FontStyle::Italic,
        FontStyle::Bold,
        FontStyle::BoldItalic,
    ];

    fn of(bold: bool, italic: bool) -> FontStyle {
        match (bold, italic) {
            (false, false) => FontStyle::Regular,
            (false, true) => FontStyle::Italic,
            (true, false) => FontStyle::Bold,
            (true, true) => FontStyle::BoldItalic,
        }
    }

    pub(crate) fn bold(self) -> bool {
        matches!(self, FontStyle::Bold | FontStyle::BoldItalic)
    }

    pub(crate) fn italic(self) -> bool {
        matches!(self, FontStyle::Italic | FontStyle::BoldItalic)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            FontStyle::Regular => t!("format.font.style.regular"),
            FontStyle::Italic => t!("format.font.style.italic"),
            FontStyle::Bold => t!("format.font.style.bold"),
            FontStyle::BoldItalic => t!("format.font.style.bold_italic"),
        }
    }
}

// What the Font tab holds besides its two text fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FontDraft {
    pub(crate) name_original: Option<String>,
    pub(crate) size_original: Option<FontSize>,
    bold: Setting<bool>,
    italic: Setting<bool>,
    underline: Setting<Underline>,
    strike: Setting<bool>,
    color: Setting<Option<Rgb>>,
}

impl FontDraft {
    // A selection too large to summarise opens with every setting blank, which touches nothing.
    pub(crate) fn open(summary: Option<FontSummary>) -> FontDraft {
        let Some(summary) = summary else {
            return FontDraft {
                name_original: None,
                size_original: None,
                bold: Setting::new(None),
                italic: Setting::new(None),
                underline: Setting::new(None),
                strike: Setting::new(None),
                color: Setting::new(None),
            };
        };
        FontDraft {
            name_original: Setting::of(summary.name).original,
            size_original: Setting::of(summary.size).original,
            bold: Setting::of(summary.bold),
            italic: Setting::of(summary.italic),
            underline: Setting::of(summary.underline),
            strike: Setting::of(summary.strike),
            color: Setting::of(summary.color),
        }
    }

    pub(crate) fn style(&self) -> Option<FontStyle> {
        Some(FontStyle::of(*self.bold.shown()?, *self.italic.shown()?))
    }

    pub(crate) fn pick_style(&mut self, style: FontStyle) {
        self.bold.set(style.bold());
        self.italic.set(style.italic());
    }

    pub(crate) fn underline(&self) -> Option<Underline> {
        self.underline.shown().copied()
    }

    pub(crate) fn underline_check(&self) -> Check {
        match self.underline() {
            None => Check::Mixed,
            Some(Underline::None) => Check::Unchecked,
            Some(_) => Check::Checked,
        }
    }

    pub(crate) fn strike_check(&self) -> Check {
        match self.strike.shown() {
            None => Check::Mixed,
            Some(false) => Check::Unchecked,
            Some(true) => Check::Checked,
        }
    }

    pub(crate) fn bold(&self) -> bool {
        self.bold.shown().copied().unwrap_or(false)
    }

    pub(crate) fn italic(&self) -> bool {
        self.italic.shown().copied().unwrap_or(false)
    }

    // Space: mixed, checked, unchecked, mixed, so a touch on a mixed setting can be undone. A
    // setting that was the same everywhere only flips.
    pub(crate) fn toggle_underline(&mut self) {
        match self.underline.shown().copied() {
            None => self.underline.set(Underline::Single),
            Some(Underline::None) if self.underline.is_mixed() => self.underline.clear(),
            Some(Underline::None) => self.underline.set(Underline::Single),
            Some(_) => self.underline.set(Underline::None),
        }
    }

    pub(crate) fn toggle_strike(&mut self) {
        match self.strike.shown().copied() {
            None => self.strike.set(true),
            Some(false) if self.strike.is_mixed() => self.strike.clear(),
            Some(false) => self.strike.set(true),
            Some(true) => self.strike.set(false),
        }
    }

    // A double or accounting underline from the file, kept until the user changes Underline.
    pub(crate) fn kept_underline(&self) -> Option<Underline> {
        match (&self.underline.edited, &self.underline.original) {
            (
                None,
                Some(
                    kind @ (Underline::Double
                    | Underline::SingleAccounting
                    | Underline::DoubleAccounting),
                ),
            ) => Some(*kind),
            _ => None,
        }
    }

    // `None` is a selection whose cells differ.
    pub(crate) fn color(&self) -> Option<Option<Rgb>> {
        self.color.shown().copied()
    }

    pub(crate) fn pick_color(&mut self, color: Option<Rgb>) {
        self.color.set(color);
    }

    pub(crate) fn has_mixed_setting(&self) -> bool {
        self.name_original.is_none()
            || self.size_original.is_none()
            || self.bold.is_mixed()
            || self.italic.is_mixed()
            || self.underline.is_mixed()
            || self.strike.is_mixed()
            || self.color.is_mixed()
    }

    // The edits OK applies: only what the user touched. A blank or unchanged field is left
    // alone, and a size or name that cannot be applied refuses the whole OK.
    pub(crate) fn changes(
        &self,
        name_text: &str,
        size_text: &str,
    ) -> Result<Vec<StyleChange>, InvalidFont> {
        let mut changes = Vec::new();
        let name = name_text.trim();
        if !name.is_empty() && self.name_original.as_deref() != Some(name) {
            let name = FontName::new(name).ok_or(InvalidFont::Name)?;
            changes.push(StyleChange::FontName(name));
        }
        let size = size_text.trim();
        if !(size.is_empty() && self.size_original.is_none()) {
            let size = parse_size(size).ok_or(InvalidFont::Size)?;
            if self.size_original != Some(size) {
                changes.push(StyleChange::FontSize(size));
            }
        }
        if let Some(bold) = self.bold.edited {
            changes.push(StyleChange::Bold(bold));
        }
        if let Some(italic) = self.italic.edited {
            changes.push(StyleChange::Italic(italic));
        }
        if let Some(kind) = self.underline.edited {
            changes.push(StyleChange::Underline(kind != Underline::None));
        }
        if let Some(strike) = self.strike.edited {
            changes.push(StyleChange::Strike(strike));
        }
        if let Some(color) = self.color.edited {
            changes.push(StyleChange::FontColor(color));
        }
        Ok(changes)
    }
}

// Whole or half points from 1 to 409, with either decimal separator.
pub(crate) fn parse_size(text: &str) -> Option<FontSize> {
    let text = text.trim().replace(',', ".");
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let separators = text.matches('.').count();
    let plain = text.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !plain || digits == 0 || separators > 1 {
        return None;
    }
    FontSize::from_points(text.parse::<f64>().ok()?)
}

pub(crate) fn size_text(size: FontSize, comma: bool) -> String {
    let text = size.to_string();
    if comma { text.replace('.', ",") } else { text }
}

// The size Up or Down picks from what is typed: the next standard size, or the end of the
// list from a blank or invalid field. `None` when the list has nowhere further to go.
pub(crate) fn stepped_size(text: &str, up: bool) -> Option<FontSize> {
    let standard = |points: u16| FontSize::from_whole_points(points);
    let Some(current) = parse_size(text) else {
        let end = if up {
            STANDARD_SIZES.last()
        } else {
            STANDARD_SIZES.first()
        };
        return end.copied().map(standard);
    };
    let sizes = STANDARD_SIZES.iter().copied().map(standard);
    if up {
        sizes.into_iter().find(|size| *size > current)
    } else {
        sizes.rev().find(|size| *size < current)
    }
}

// The row of the standard list that holds `size`.
pub(crate) fn standard_row(size: FontSize) -> Option<usize> {
    STANDARD_SIZES
        .iter()
        .position(|points| FontSize::from_whole_points(*points) == size)
}

#[cfg(test)]
mod tests {
    use zenkai_types::{FontSize, FontSummary, Rgb, StyleChange, Underline, Uniform};

    use super::{
        Check, FontDraft, FontStyle, InvalidFont, parse_size, size_text, standard_row, stepped_size,
    };

    fn same() -> FontSummary {
        FontSummary {
            name: Uniform::Same("Calibri".to_string()),
            size: Uniform::Same(FontSize::from_whole_points(11)),
            bold: Uniform::Same(false),
            italic: Uniform::Same(true),
            underline: Uniform::Same(Underline::None),
            strike: Uniform::Same(false),
            color: Uniform::Same(None),
        }
    }

    fn mixed() -> FontSummary {
        FontSummary {
            name: Uniform::Mixed,
            size: Uniform::Mixed,
            bold: Uniform::Mixed,
            italic: Uniform::Mixed,
            underline: Uniform::Mixed,
            strike: Uniform::Mixed,
            color: Uniform::Mixed,
        }
    }

    fn size(points: f64) -> FontSize {
        FontSize::from_points(points).unwrap()
    }

    #[test]
    fn a_dialog_nothing_was_changed_in_applies_nothing() {
        let draft = FontDraft::open(Some(same()));
        assert_eq!(draft.changes("Calibri", "11"), Ok(Vec::new()));
        assert_eq!(draft.changes("  Calibri ", " 11 "), Ok(Vec::new()));
    }

    #[test]
    fn only_a_changed_size_is_applied_and_names_and_bold_stay() {
        let draft = FontDraft::open(Some(same()));
        assert_eq!(
            draft.changes("Calibri", "12"),
            Ok(vec![StyleChange::FontSize(size(12.0))])
        );
    }

    #[test]
    fn a_changed_name_is_applied_alone() {
        let draft = FontDraft::open(Some(same()));
        let changes = draft.changes("Georgia", "11").unwrap();
        assert_eq!(changes.len(), 1);
        assert!(matches!(&changes[0], StyleChange::FontName(name) if name.as_str() == "Georgia"));
    }

    #[test]
    fn blank_fields_of_a_mixed_selection_apply_nothing() {
        let draft = FontDraft::open(Some(mixed()));
        assert_eq!(draft.changes("", ""), Ok(Vec::new()));
        assert_eq!(draft.style(), None);
        assert_eq!(draft.underline_check(), Check::Mixed);
        assert_eq!(draft.strike_check(), Check::Mixed);
        assert_eq!(draft.color(), None);
    }

    #[test]
    fn a_selection_too_large_to_summarise_opens_blank_and_touches_nothing() {
        let draft = FontDraft::open(None);
        assert_eq!(draft.changes("", ""), Ok(Vec::new()));
        assert!(draft.has_mixed_setting());
    }

    #[test]
    fn typing_a_size_or_name_into_a_mixed_selection_makes_it_an_edit() {
        let draft = FontDraft::open(Some(mixed()));
        let changes = draft.changes("Arial", "9.5").unwrap();
        assert_eq!(changes.len(), 2);
        assert!(matches!(&changes[0], StyleChange::FontName(name) if name.as_str() == "Arial"));
        assert_eq!(changes[1], StyleChange::FontSize(size(9.5)));
    }

    #[test]
    fn a_style_sets_bold_and_italic_together() {
        let mut draft = FontDraft::open(Some(same()));
        assert_eq!(draft.style(), Some(FontStyle::Italic));
        draft.pick_style(FontStyle::Bold);
        assert_eq!(draft.style(), Some(FontStyle::Bold));
        assert_eq!(
            draft.changes("Calibri", "11"),
            Ok(vec![StyleChange::Bold(true), StyleChange::Italic(false)])
        );
    }

    #[test]
    fn a_style_of_a_mixed_selection_shows_no_row_until_one_is_picked() {
        let mut draft = FontDraft::open(Some(mixed()));
        assert_eq!(draft.style(), None);
        draft.pick_style(FontStyle::Regular);
        assert_eq!(draft.style(), Some(FontStyle::Regular));
    }

    #[test]
    fn space_on_a_mixed_check_goes_mixed_checked_unchecked_mixed() {
        let mut draft = FontDraft::open(Some(mixed()));
        let mut seen = vec![draft.strike_check()];
        for _ in 0..3 {
            draft.toggle_strike();
            seen.push(draft.strike_check());
        }
        assert_eq!(
            seen,
            [Check::Mixed, Check::Checked, Check::Unchecked, Check::Mixed]
        );
        assert_eq!(draft.changes("", ""), Ok(Vec::new()));

        let mut seen = vec![draft.underline_check()];
        for _ in 0..3 {
            draft.toggle_underline();
            seen.push(draft.underline_check());
        }
        assert_eq!(
            seen,
            [Check::Mixed, Check::Checked, Check::Unchecked, Check::Mixed]
        );
    }

    #[test]
    fn space_on_a_uniform_check_only_flips_it() {
        let mut draft = FontDraft::open(Some(same()));
        draft.toggle_strike();
        assert_eq!(draft.strike_check(), Check::Checked);
        draft.toggle_strike();
        assert_eq!(draft.strike_check(), Check::Unchecked);
        draft.toggle_strike();
        assert_eq!(draft.strike_check(), Check::Checked);
        assert_eq!(
            draft.changes("Calibri", "11"),
            Ok(vec![StyleChange::Strike(true)])
        );
    }

    #[test]
    fn a_double_underline_from_the_file_is_kept_until_underline_is_changed() {
        let mut summary = same();
        summary.underline = Uniform::Same(Underline::Double);
        let mut draft = FontDraft::open(Some(summary));
        assert_eq!(draft.underline_check(), Check::Checked);
        assert_eq!(draft.kept_underline(), Some(Underline::Double));
        assert_eq!(draft.changes("Calibri", "11"), Ok(Vec::new()));

        draft.toggle_underline();
        assert_eq!(draft.underline_check(), Check::Unchecked);
        assert_eq!(draft.kept_underline(), None);
        assert_eq!(
            draft.changes("Calibri", "11"),
            Ok(vec![StyleChange::Underline(false)])
        );
        draft.toggle_underline();
        assert_eq!(
            draft.changes("Calibri", "11"),
            Ok(vec![StyleChange::Underline(true)])
        );
    }

    #[test]
    fn the_colour_is_applied_only_once_picked_and_automatic_clears_it() {
        let mut draft = FontDraft::open(Some(same()));
        assert_eq!(draft.color(), Some(None));
        draft.pick_color(Some(Rgb(0xC0_00_00)));
        assert_eq!(
            draft.changes("Calibri", "11"),
            Ok(vec![StyleChange::FontColor(Some(Rgb(0xC0_00_00)))])
        );
        draft.pick_color(None);
        assert_eq!(
            draft.changes("Calibri", "11"),
            Ok(vec![StyleChange::FontColor(None)])
        );
    }

    #[test]
    fn a_size_that_is_not_a_size_refuses_the_ok() {
        let draft = FontDraft::open(Some(same()));
        for bad in ["0", "410", "10.3", "", "abc", "1e1", "-5", "1.2.3"] {
            assert_eq!(
                draft.changes("Calibri", bad),
                Err(InvalidFont::Size),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn sizes_parse_with_either_separator_inside_excels_range() {
        assert_eq!(parse_size("10.5"), Some(size(10.5)));
        assert_eq!(parse_size("10,5"), Some(size(10.5)));
        assert_eq!(parse_size(" 11 "), Some(size(11.0)));
        assert_eq!(parse_size("1"), Some(size(1.0)));
        assert_eq!(parse_size("409"), Some(size(409.0)));
        assert_eq!(parse_size("409.5"), None);
        assert_eq!(parse_size("0"), None);
        assert_eq!(parse_size("410"), None);
        assert_eq!(parse_size("10.25"), None);
        assert_eq!(parse_size("."), None);
        assert_eq!(parse_size("+11"), None);
    }

    #[test]
    fn the_size_field_shows_the_locale_separator() {
        assert_eq!(size_text(size(10.5), false), "10.5");
        assert_eq!(size_text(size(10.5), true), "10,5");
        assert_eq!(size_text(size(11.0), true), "11");
    }

    #[test]
    fn up_and_down_step_through_the_standard_sizes_from_any_value() {
        assert_eq!(stepped_size("11", true), Some(size(12.0)));
        assert_eq!(stepped_size("11", false), Some(size(10.0)));
        assert_eq!(stepped_size("13", true), Some(size(14.0)));
        assert_eq!(stepped_size("13", false), Some(size(12.0)));
        assert_eq!(stepped_size("72", true), None);
        assert_eq!(stepped_size("8", false), None);
        assert_eq!(stepped_size("", false), Some(size(8.0)));
        assert_eq!(stepped_size("", true), Some(size(72.0)));
        assert_eq!(stepped_size("zz", false), Some(size(8.0)));
    }

    #[test]
    fn the_standard_list_marks_the_row_of_a_whole_size() {
        assert_eq!(standard_row(size(8.0)), Some(0));
        assert_eq!(standard_row(size(11.0)), Some(3));
        assert_eq!(standard_row(size(11.5)), None);
    }

    #[test]
    fn a_name_excel_cannot_hold_refuses_the_ok_instead_of_vanishing() {
        let draft = FontDraft::open(Some(same()));
        let too_long = "x".repeat(32);
        for bad in ["Ari\u{7}al", "Tab\there", too_long.as_str()] {
            assert_eq!(draft.changes(bad, "11"), Err(InvalidFont::Name), "{bad:?}");
        }
        assert!(draft.changes(&"x".repeat(31), "11").is_ok());
    }
}
