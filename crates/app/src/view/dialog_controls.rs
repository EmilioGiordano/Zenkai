use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::calm::Calm;
use crate::focus_ring::gap_ring;
use crate::interface_scale::rem_px;

const GLYPH_SIZE: f32 = 16.0;
const DOT_SIZE: f32 = 7.0;
const CHECK_SIZE: f32 = 10.0;
const CHECKBOX_RADIUS: f32 = 4.0;
const ROW_RADIUS: f32 = 6.0;
const ROW_PADDING: f32 = 8.0;
const THIN: f32 = 1.0;
const CHECKED_RING: f32 = 1.5;

fn border_width<E: Styled>(mut element: E, width: f32) -> E {
    let width: AbsoluteLength = px(width).into();
    let edges = &mut element.style().border_widths;
    edges.top = Some(width);
    edges.right = Some(width);
    edges.bottom = Some(width);
    edges.left = Some(width);
    element
}

fn glyph() -> Div {
    div()
        .size(rem_px(GLYPH_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
}

// Both glyphs keep their own border and fill when the keyboard is on them and gain a ring
// set off by a gap, in the colour of the washed row they sit in.
pub(super) fn radio_circle(selected: bool, ring: bool, calm: &Calm) -> Div {
    let circle = glyph().rounded_full();
    let circle = if selected {
        border_width(circle, CHECKED_RING)
            .border_color(calm.primary_bg)
            .bg(calm.dialog_bg)
            .child(
                div()
                    .size(rem_px(DOT_SIZE))
                    .rounded_full()
                    .bg(calm.primary_bg),
            )
    } else {
        let width = if calm.high_contrast {
            CHECKED_RING
        } else {
            THIN
        };
        border_width(circle, width)
            .border_color(calm.control_border)
            .bg(calm.field_bg)
    };
    circle.when(ring, |circle| circle.shadow(gap_ring(calm, calm.row_wash)))
}

pub(super) fn check_box(checked: bool, ring: bool, calm: &Calm) -> Div {
    let boxed = glyph().rounded(px(CHECKBOX_RADIUS)).border_1();
    let boxed = if checked {
        boxed
            .border_color(calm.primary_bg)
            .bg(calm.primary_bg)
            .child(
                Icon::new(IconName::Check)
                    .size(rem_px(CHECK_SIZE))
                    .text_color(calm.primary_fg),
            )
    } else {
        boxed.border_color(calm.control_border).bg(calm.field_bg)
    };
    boxed.when(ring, |boxed| boxed.shadow(gap_ring(calm, calm.row_wash)))
}

// The row of a radio or a checkbox: a wash under the pointer, and under the keyboard in place
// of a border around the label. It sits 8px wide of the text, so the label lines up with
// the section title above it.
pub(super) fn option_row<E: Styled + StatefulInteractiveElement>(
    row: E,
    ring: bool,
    calm: &Calm,
) -> E {
    let wash = calm.row_wash;
    let row = row
        .rounded(px(ROW_RADIUS))
        .px(rem_px(ROW_PADDING))
        .mx(rem_px(-ROW_PADDING))
        .hover(move |style| style.bg(wash));
    if ring { row.bg(wash) } else { row }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use gpui_kit::{Styled, px};

    use super::{check_box, radio_circle};
    use crate::calm::Calm;
    use crate::focus_ring::take_rings_drawn;

    fn shadows(mut glyph: gpui_kit::Div) -> usize {
        glyph.style().box_shadow.as_ref().map_or(0, Vec::len)
    }

    #[test]
    fn a_glyph_gets_a_gap_ring_only_when_the_keyboard_is_on_it_checked_or_not() {
        let calm = Calm::new(&Theme::default(), false);
        take_rings_drawn();
        for checked in [false, true] {
            assert_eq!(shadows(radio_circle(checked, false, &calm)), 0);
            assert_eq!(shadows(check_box(checked, false, &calm)), 0);
            assert_eq!(shadows(radio_circle(checked, true, &calm)), 3);
            assert_eq!(shadows(check_box(checked, true, &calm)), 3);
        }
        assert_eq!(take_rings_drawn(), 4);
    }

    #[test]
    fn a_checked_radio_has_a_thicker_neutral_ring_than_an_unchecked_one() {
        let calm = Calm::new(&Theme::default(), false);
        let mut checked = radio_circle(true, false, &calm);
        let mut unchecked = radio_circle(false, false, &calm);
        assert_eq!(checked.style().border_widths.left, Some(px(1.5).into()),);
        assert_eq!(unchecked.style().border_widths.left, Some(px(1.0).into()));
        assert_eq!(checked.style().border_color, Some(calm.primary_bg));
        assert_eq!(unchecked.style().border_color, Some(calm.control_border));
    }
}
