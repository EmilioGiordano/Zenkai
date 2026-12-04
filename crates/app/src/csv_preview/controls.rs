use gpui_kit::base::h_flex;
use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::interface_scale::rem_px;

// The label split around the letter its Alt key is, so the letter can be underlined while Alt
// is held. A key the label does not hold leaves it whole.
pub struct Mnemonic<'a> {
    pub before: &'a str,
    pub letter: &'a str,
    pub after: &'a str,
}

pub fn mnemonic<'a>(label: &'a str, key: &str) -> Mnemonic<'a> {
    let found = key.chars().next().and_then(|key| {
        label
            .char_indices()
            .find(|(_, letter)| letter.eq_ignore_ascii_case(&key))
    });
    match found {
        Some((at, letter)) => {
            let end = at + letter.len_utf8();
            Mnemonic {
                before: &label[..at],
                letter: &label[at..end],
                after: &label[end..],
            }
        }
        None => Mnemonic {
            before: label,
            letter: "",
            after: "",
        },
    }
}

// A label that has no letter for its Alt key shows the key after it, as Windows does for a key
// the text does not hold; where there is no Alt key, it shows nothing of it.
pub fn labelled(label: &str, key: &str, underlined: bool) -> Div {
    let parts = mnemonic(label, key);
    let underlined = cfg!(not(target_os = "macos")) && underlined;
    let underline = |letter: Div| letter.when(underlined, |letter| letter.underline());
    let line = h_flex().whitespace_nowrap();
    if parts.letter.is_empty() {
        let named = cfg!(not(target_os = "macos")) && !key.is_empty();
        return line
            .gap(px(4.0))
            .child(label.to_string())
            .when(named, |line| {
                line.child(
                    h_flex()
                        .child("(")
                        .child(underline(div()).child(key.to_string()))
                        .child(")"),
                )
            });
    }
    line.child(parts.before.to_string())
        .child(underline(div()).child(parts.letter.to_string()))
        .child(parts.after.to_string())
}

pub fn ring_color(theme: &Theme) -> Hsla {
    crate::focus_ring::focus_ring(theme)
        .first()
        .map_or(theme.ring, |layer| layer.color)
}

pub fn focus_ring(theme: &Theme) -> Div {
    div()
        .absolute()
        .top(px(-RING_REACH))
        .left(px(-RING_REACH))
        .right(px(-RING_REACH))
        .bottom(px(-RING_REACH))
        .rounded(px(4.0))
        .border_1()
        .border_color(ring_color(theme))
}

pub const DISABLED_OPACITY: f32 = 0.55;
// How far past its stop the focus ring is drawn.
pub const RING_REACH: f32 = 2.0;
const BOX: f32 = 16.0;

pub fn checkbox_box(checked: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rem_px(BOX))
        .rounded(px(4.0))
        .border_2()
        .border_color(theme.foreground)
        .when(checked, |this| {
            this.bg(theme.primary)
                .text_color(theme.primary_foreground)
                .text_size(px(12.0))
                .child("\u{2713}")
        })
}

pub fn radio_box(selected: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rem_px(BOX))
        .rounded_full()
        .border_2()
        .border_color(theme.foreground)
        .when(selected, |this| {
            this.child(div().size(rem_px(8.0)).rounded_full().bg(theme.foreground))
        })
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use gpui_kit::{Styled, rgb};

    use super::{RING_REACH, focus_ring, mnemonic, ring_color};

    #[test]
    fn the_overlay_ring_reaches_two_pixels_and_uses_the_shared_ring_colour() {
        let mut theme = Theme::default();
        theme.popover = rgb(0xFFFFFF).into();
        theme.foreground = rgb(0x000000).into();
        theme.ring = theme.popover;
        let shared = crate::focus_ring::focus_ring(&theme);
        assert_eq!(RING_REACH, 2.0);
        assert_eq!(ring_color(&theme), shared[0].color);
        let mut overlay = focus_ring(&theme);
        assert_eq!(overlay.style().border_color, Some(shared[0].color));
    }

    #[test]
    fn the_letter_of_an_alt_key_is_found_in_the_label_whatever_its_case() {
        let general = mnemonic("General", "G");
        assert_eq!(
            (general.before, general.letter, general.after),
            ("", "G", "eneral")
        );
        let keep = mnemonic("Keep everything as text", "k");
        assert_eq!(keep.letter, "K");
        let text = mnemonic("Texto", "T");
        assert_eq!((text.before, text.letter, text.after), ("", "T", "exto"));
    }

    #[test]
    fn a_label_without_the_letter_stays_whole() {
        let none = mnemonic("Mantener todo como texto", "K");
        assert_eq!(none.before, "Mantener todo como texto");
        assert_eq!(none.letter, "");
        let accented = mnemonic("\u{c1}rbol", "r");
        assert_eq!((accented.before, accented.letter), ("\u{c1}", "r"));
    }
}
