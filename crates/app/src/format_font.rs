use gpui_kit::component::input::InputState;
use gpui_kit::{Entity, FocusHandle, UniformListScrollHandle};
use zenkai_types::{FontSize, Rgb, Underline};

use crate::font_draft::FontDraft;
use crate::tab_colors::{COLUMNS, Swatch, THEME_ROWS};

// Where the colour card's focus is: Automatic above the grids, or one swatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorAt {
    Automatic,
    Swatch(Swatch),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

// Arrows move in two dimensions and never wrap sideways. Up from the first theme row reaches
// Automatic and Down from it returns to the swatch that was left, kept in `back`.
pub(crate) fn moved(from: ColorAt, back: Swatch, key: Move) -> (ColorAt, Swatch) {
    let swatch = match from {
        ColorAt::Automatic => {
            return match key {
                Move::Down | Move::PageDown => (ColorAt::Swatch(back), back),
                _ => (from, back),
            };
        }
        ColorAt::Swatch(swatch) => swatch,
    };
    let (row, col) = match swatch {
        Swatch::Theme { row, col } => (row, col),
        Swatch::Standard { col } => (THEME_ROWS, col),
    };
    let at = |row: usize, col: usize| {
        if row >= THEME_ROWS {
            Swatch::Standard { col }
        } else {
            Swatch::Theme { row, col }
        }
    };
    let next = match key {
        Move::Left => at(row, col.saturating_sub(1)),
        Move::Right => at(row, (col + 1).min(COLUMNS - 1)),
        Move::Home => at(row, 0),
        Move::End => at(row, COLUMNS - 1),
        Move::Down | Move::PageDown => at((row + 1).min(THEME_ROWS), col),
        Move::Up | Move::PageUp if row == 0 => return (ColorAt::Automatic, swatch),
        Move::Up | Move::PageUp => at(row - 1, col),
    };
    (ColorAt::Swatch(next), back)
}

// `shown` is the colour of the setting: nothing for a selection whose cells differ, `Some(None)`
// for Automatic.
fn starts_at(shown: Option<Option<Rgb>>) -> (ColorAt, Swatch) {
    match shown {
        Some(None) => (ColorAt::Automatic, Swatch::FIRST),
        Some(Some(color)) => {
            let swatch = Swatch::of(color).unwrap_or(Swatch::FIRST);
            (ColorAt::Swatch(swatch), swatch)
        }
        None => (ColorAt::Swatch(Swatch::FIRST), Swatch::FIRST),
    }
}

pub(crate) struct ColorCard {
    pub(crate) focus: FocusHandle,
    pub(crate) at: ColorAt,
    pub(crate) back: Swatch,
}

impl ColorCard {
    // Opens on the swatch that holds the colour shown, else on the first one.
    pub(crate) fn new(focus: FocusHandle, shown: Option<Option<Rgb>>) -> ColorCard {
        let (at, back) = starts_at(shown);
        ColorCard { focus, at, back }
    }

    pub(crate) fn go(&mut self, key: Move) {
        let (at, back) = moved(self.at, self.back, key);
        self.at = at;
        self.back = back;
    }
}

pub(crate) struct FontPane {
    pub(crate) draft: FontDraft,
    pub(crate) name: Entity<InputState>,
    pub(crate) size: Entity<InputState>,
    // The text the name field held after the last change, to tell typing from deleting.
    pub(crate) last_name: String,
    // The row of the installed list the field names, when it names one.
    pub(crate) font_row: Option<usize>,
    // The name that is not installed here, for the warning line.
    pub(crate) missing: Option<String>,
    // The preview keeps the last valid size while the field is wrong.
    pub(crate) preview_size: FontSize,
    pub(crate) size_refused: bool,
    pub(crate) color: Option<ColorCard>,
    pub(crate) font_scroll: UniformListScrollHandle,
    pub(crate) size_scroll: UniformListScrollHandle,
    pub(crate) style_focus: FocusHandle,
    pub(crate) underline_focus: FocusHandle,
    pub(crate) strike_focus: FocusHandle,
    pub(crate) color_focus: FocusHandle,
}

// The row a list key moves to; `None` when the key does not move a list or the list is empty.
// From no row at all, going down picks the first one and going up the last.
pub(crate) fn stepped_row(
    current: Option<usize>,
    key: Move,
    len: usize,
    page: usize,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let Some(row) = current else {
        return match key {
            Move::Down | Move::PageDown | Move::Home => Some(0),
            Move::Up | Move::PageUp | Move::End => Some(last),
            Move::Left | Move::Right => None,
        };
    };
    match key {
        Move::Up => Some(row.saturating_sub(1)),
        Move::Down => Some((row + 1).min(last)),
        Move::PageUp => Some(row.saturating_sub(page)),
        Move::PageDown => Some((row + page).min(last)),
        Move::Home => Some(0),
        Move::End => Some(last),
        Move::Left | Move::Right => None,
    }
}

// The one line under the lists, in the order the design gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    NotInstalled(String),
    NoFonts,
    KeptUnderline(Underline),
    Mixed,
    OnlyChanges,
}

#[derive(Clone, Copy)]
pub(crate) struct HintInput<'a> {
    pub(crate) missing: Option<&'a str>,
    pub(crate) fonts_unavailable: bool,
    pub(crate) kept_underline: Option<Underline>,
    pub(crate) mixed: bool,
    pub(crate) several_cells: bool,
}

pub(crate) fn hint(input: HintInput) -> Option<Hint> {
    if let Some(name) = input.missing {
        Some(Hint::NotInstalled(name.to_string()))
    } else if input.fonts_unavailable {
        Some(Hint::NoFonts)
    } else if let Some(kind) = input.kept_underline {
        Some(Hint::KeptUnderline(kind))
    } else if input.mixed {
        Some(Hint::Mixed)
    } else {
        input.several_cells.then_some(Hint::OnlyChanges)
    }
}

impl FontPane {
    pub(crate) fn hint(&self, fonts_unavailable: bool, several_cells: bool) -> Option<Hint> {
        hint(HintInput {
            missing: self.missing.as_deref(),
            fonts_unavailable,
            kept_underline: self.draft.kept_underline(),
            mixed: self.draft.has_mixed_setting(),
            several_cells,
        })
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{Rgb, Underline};

    use super::{ColorAt, Hint, HintInput, Move, hint, moved, starts_at, stepped_row};
    use crate::tab_colors::{COLUMNS, Swatch, THEME_ROWS};

    const FIRST: Swatch = Swatch::FIRST;

    fn theme(row: usize, col: usize) -> Swatch {
        Swatch::Theme { row, col }
    }

    fn go(from: ColorAt, back: Swatch, keys: &[Move]) -> (ColorAt, Swatch) {
        keys.iter()
            .fold((from, back), |(at, back), key| moved(at, back, *key))
    }

    #[test]
    fn arrows_move_in_two_dimensions_and_do_not_wrap_sideways() {
        let (at, _) = go(ColorAt::Swatch(FIRST), FIRST, &[Move::Left]);
        assert_eq!(at, ColorAt::Swatch(FIRST));
        let (at, _) = go(
            ColorAt::Swatch(FIRST),
            FIRST,
            &[Move::Right, Move::Right, Move::Down],
        );
        assert_eq!(at, ColorAt::Swatch(theme(1, 2)));
        let (at, _) = go(
            ColorAt::Swatch(theme(3, COLUMNS - 1)),
            FIRST,
            &[Move::Right],
        );
        assert_eq!(at, ColorAt::Swatch(theme(3, COLUMNS - 1)));
    }

    #[test]
    fn home_and_end_go_to_the_ends_of_the_row() {
        let (at, _) = go(ColorAt::Swatch(theme(2, 4)), FIRST, &[Move::End]);
        assert_eq!(at, ColorAt::Swatch(theme(2, COLUMNS - 1)));
        let (at, _) = go(ColorAt::Swatch(theme(2, 4)), FIRST, &[Move::Home]);
        assert_eq!(at, ColorAt::Swatch(theme(2, 0)));
    }

    #[test]
    fn down_from_the_last_theme_row_enters_the_standard_row_and_stops_there() {
        let last = ColorAt::Swatch(theme(THEME_ROWS - 1, 7));
        let (at, _) = go(last, FIRST, &[Move::Down]);
        assert_eq!(at, ColorAt::Swatch(Swatch::Standard { col: 7 }));
        let (at, _) = go(at, FIRST, &[Move::Down]);
        assert_eq!(at, ColorAt::Swatch(Swatch::Standard { col: 7 }));
        let (at, _) = go(at, FIRST, &[Move::Up]);
        assert_eq!(at, last);
    }

    #[test]
    fn up_from_the_first_row_reaches_automatic_and_down_returns_to_where_it_left() {
        let start = theme(0, 4);
        let (at, back) = go(ColorAt::Swatch(start), FIRST, &[Move::Up]);
        assert_eq!((at, back), (ColorAt::Automatic, start));
        let (at, back) = go(at, back, &[Move::Left, Move::Right, Move::Home, Move::Up]);
        assert_eq!((at, back), (ColorAt::Automatic, start));
        let (at, _) = go(at, back, &[Move::Down]);
        assert_eq!(at, ColorAt::Swatch(start));
    }

    #[test]
    fn the_card_opens_on_the_colour_shown() {
        let green = Swatch::Standard { col: 5 };
        assert_eq!(
            starts_at(Some(Some(green.rgb()))),
            (ColorAt::Swatch(green), green)
        );
        assert_eq!(starts_at(Some(None)), (ColorAt::Automatic, FIRST));
        assert_eq!(starts_at(None), (ColorAt::Swatch(FIRST), FIRST));
        let outside = Some(Some(Rgb(0x12_34_56)));
        assert_eq!(starts_at(outside), (ColorAt::Swatch(FIRST), FIRST));
    }

    fn input() -> HintInput<'static> {
        HintInput {
            missing: None,
            fonts_unavailable: false,
            kept_underline: None,
            mixed: false,
            several_cells: false,
        }
    }

    #[test]
    fn the_hint_line_shows_one_message_in_the_designed_order() {
        let all = HintInput {
            missing: Some("Zapfino"),
            fonts_unavailable: true,
            kept_underline: Some(Underline::Double),
            mixed: true,
            several_cells: true,
        };
        assert_eq!(hint(all), Some(Hint::NotInstalled("Zapfino".to_string())));
        let without_name = HintInput {
            missing: None,
            ..all
        };
        assert_eq!(hint(without_name), Some(Hint::NoFonts));
        let without_list = HintInput {
            fonts_unavailable: false,
            ..without_name
        };
        assert_eq!(
            hint(without_list),
            Some(Hint::KeptUnderline(Underline::Double))
        );
        let without_kept = HintInput {
            kept_underline: None,
            ..without_list
        };
        assert_eq!(hint(without_kept), Some(Hint::Mixed));
        let uniform = HintInput {
            mixed: false,
            ..without_kept
        };
        assert_eq!(hint(uniform), Some(Hint::OnlyChanges));
    }

    #[test]
    fn one_uniform_cell_needs_no_hint() {
        assert_eq!(hint(input()), None);
    }

    #[test]
    fn list_keys_move_the_row_and_stop_at_the_ends() {
        assert_eq!(stepped_row(Some(2), Move::Down, 10, 5), Some(3));
        assert_eq!(stepped_row(Some(2), Move::Up, 10, 5), Some(1));
        assert_eq!(stepped_row(Some(0), Move::Up, 10, 5), Some(0));
        assert_eq!(stepped_row(Some(9), Move::Down, 10, 5), Some(9));
        assert_eq!(stepped_row(Some(2), Move::PageDown, 10, 5), Some(7));
        assert_eq!(stepped_row(Some(8), Move::PageDown, 10, 5), Some(9));
        assert_eq!(stepped_row(Some(2), Move::PageUp, 10, 5), Some(0));
        assert_eq!(stepped_row(Some(4), Move::Home, 10, 5), Some(0));
        assert_eq!(stepped_row(Some(4), Move::End, 10, 5), Some(9));
        assert_eq!(stepped_row(Some(4), Move::Left, 10, 5), None);
    }

    #[test]
    fn from_no_row_down_picks_the_first_and_up_the_last() {
        assert_eq!(stepped_row(None, Move::Down, 4, 5), Some(0));
        assert_eq!(stepped_row(None, Move::Up, 4, 5), Some(3));
        assert_eq!(stepped_row(None, Move::Right, 4, 5), None);
        assert_eq!(stepped_row(Some(0), Move::Down, 0, 5), None);
        assert_eq!(stepped_row(None, Move::Down, 0, 5), None);
    }
}
