use gpui_kit::base::v_flex;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::calm::{Calm, FieldMode, field_surface};
use crate::interface_scale::rem_px;

pub(crate) const SECTION_GAP: f32 = 16.0;
pub(crate) const OPTION_HEIGHT: f32 = 28.0;
pub(crate) const OPTION_GAP: f32 = 10.0;
pub(crate) const DESCRIBED_PADDING: f32 = 5.0;

const GLYPH_SIZE: f32 = 16.0;
const DOT_SIZE: f32 = 7.0;
const CHECK_SIZE: f32 = 10.0;
const CHECKBOX_RADIUS: f32 = 4.0;
const ROW_RADIUS: f32 = 6.0;
const ROW_PADDING: f32 = 8.0;
const SECTION_PADDING: (f32, f32) = (10.0, 12.0);
const THIN: f32 = 1.0;
const CHECKED_RING: f32 = 1.5;
const LIST_BAR: f32 = 2.0;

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
pub(crate) fn radio_circle(selected: bool, ring: bool, calm: &Calm) -> Div {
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
    circle.when(ring, |circle| circle.shadow(calm.gap_focus(calm.row_wash)))
}

pub(crate) fn check_box(checked: bool, ring: bool, calm: &Calm) -> Div {
    check_box_mark(checked.then_some(IconName::Check), ring, calm)
}

pub(crate) fn check_box_mark(mark: Option<IconName>, ring: bool, calm: &Calm) -> Div {
    let boxed = glyph().rounded(px(CHECKBOX_RADIUS)).border_1();
    let boxed = if let Some(icon) = mark {
        boxed
            .border_color(calm.primary_bg)
            .bg(calm.primary_bg)
            .child(
                Icon::new(icon)
                    .size(rem_px(CHECK_SIZE))
                    .text_color(calm.primary_fg),
            )
    } else {
        boxed.border_color(calm.control_border).bg(calm.field_bg)
    };
    boxed.when(ring, |boxed| boxed.shadow(calm.gap_focus(calm.row_wash)))
}

// A section of options sits straight on the dialog; high contrast keeps its box.
pub(crate) fn group_box(calm: &Calm) -> Div {
    if calm.high_contrast {
        v_flex()
            .px(rem_px(SECTION_PADDING.1))
            .py(rem_px(SECTION_PADDING.0))
            .border_1()
            .border_color(calm.hairline)
            .rounded_md()
    } else {
        v_flex()
    }
}

// The small muted text above a control or under a title.
pub(crate) fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(Calm::of(cx).muted_text)
        .child(text.into())
}

// The line between two stacked sections; high contrast has their boxes instead.
pub(crate) fn section_divider(calm: &Calm) -> Option<Div> {
    (!calm.high_contrast).then(|| div().h(px(1.0)).w_full().flex_none().bg(calm.hairline))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldState {
    Editable,
    Disabled,
    Invalid,
}

// A single-line field: the calm surface around the input, which draws nothing of its own.
pub(crate) fn text_field(
    id: impl Into<ElementId>,
    aria: impl Into<SharedString>,
    input: &Entity<InputState>,
    (height, state): (f32, FieldState),
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let focused = input.focus_handle(cx).is_focused(window);
    let field = field_surface(
        div()
            .id(id)
            .min_w_0()
            .h(rem_px(height))
            .px(rem_px(8.0))
            .flex()
            .items_center(),
        &calm,
        if state == FieldState::Disabled {
            FieldMode::Disabled
        } else {
            FieldMode::of(focused, state == FieldState::Invalid)
        },
    );
    field.child(
        Input::new(input)
            .px_0()
            .appearance(false)
            .bordered(false)
            .focus_bordered(false)
            .disabled(state == FieldState::Disabled)
            .aria_label(aria.into()),
    )
}

// The panel of a calm dialog: a shell that keeps every press from reaching the sheet behind.
pub(crate) fn dialog_panel(calm: &Calm, width: f32) -> Div {
    calm.shell(v_flex())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .w(rem_px(width))
        .gap(rem_px(SECTION_GAP))
}

// The shape of the row of a radio or a checkbox. It sits 8px wide of the text, so the label
// lines up with the section title above it.
fn row_shape<E: Styled>(row: E) -> E {
    row.rounded(px(ROW_RADIUS))
        .px(rem_px(ROW_PADDING))
        .mx(rem_px(-ROW_PADDING))
}

// A wash under the pointer, and under the keyboard in place of a border around the label;
// high contrast has no wash for the keyboard, only the ring on the glyph over a black row.
pub(crate) fn washed_row<E: Styled + StatefulInteractiveElement>(
    row: E,
    ring: bool,
    calm: &Calm,
) -> E {
    let wash = calm.row_wash;
    let row = row.hover(move |style| style.bg(wash));
    if !ring {
        row
    } else if calm.high_contrast {
        row.bg(calm.field_bg)
    } else {
        row.bg(wash)
    }
}

pub(crate) fn option_row<E: Styled + StatefulInteractiveElement>(
    row: E,
    ring: bool,
    calm: &Calm,
) -> E {
    row_shape(washed_row(row, ring, calm))
}

// A row the pointer cannot use: it keeps the shape, gives no wash and reads as disabled.
pub(crate) fn unavailable_option_row<E: Styled + StatefulInteractiveElement>(row: E) -> E {
    row_shape(announce_disabled(row))
}

// The node of a control that does nothing says so to a screen reader: its role and name
// alone read as an enabled control. The flag is written through a hook that only runs while
// assistive technology is connected.
pub(crate) fn announce_disabled<E: StatefulInteractiveElement>(element: E) -> E {
    #[cfg(test)]
    note_disabled_announced();
    element.a11y_synthetic_children(|builder| {
        builder.parent_node().set_disabled();
    })
}

// Counts the controls a frame announced as disabled, so a test reads what render did: the
// accessibility tree is not built under test.
#[cfg(test)]
thread_local! {
    static DISABLED_ANNOUNCED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_disabled_announced() {
    DISABLED_ANNOUNCED.with(|announced| announced.set(announced.get() + 1));
}

#[cfg(test)]
pub(super) fn take_disabled_announced() -> usize {
    DISABLED_ANNOUNCED.with(|announced| announced.replace(0))
}

pub(crate) fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

// A row that stands for one choice among several says whether it is the chosen one, so a
// screen reader does not have to rely on the check mark and the weight of the label.
pub(crate) fn announce_toggled<E: StatefulInteractiveElement>(element: E, on: bool) -> E {
    #[cfg(test)]
    note_toggled_announced(on);
    element.aria_toggled(toggled(on))
}

// What a frame announced through `announce_toggled`, in drawing order: the accessibility
// tree is not built under test.
#[cfg(test)]
thread_local! {
    static TOGGLES_ANNOUNCED: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn note_toggled_announced(on: bool) {
    TOGGLES_ANNOUNCED.with(|announced| announced.borrow_mut().push(on));
}

#[cfg(test)]
pub(super) fn take_toggles_announced() -> Vec<bool> {
    TOGGLES_ANNOUNCED.with(|announced| announced.take())
}

// A row of an open list. The row the keyboard is on has a stronger fill and a bar at its left
// edge, two pixels of ink that do not depend on the colour; high contrast rings it in the
// focus colour instead. A row under the pointer only gets the wash.
pub(crate) fn list_option<E: Styled + StatefulInteractiveElement>(
    mut row: E,
    highlighted: bool,
    calm: &Calm,
) -> E {
    let wash = calm.row_wash;
    let row = if calm.high_contrast {
        border_width(row.rounded_sm(), LIST_BAR).border_color(if highlighted {
            calm.focus_border
        } else {
            transparent_black()
        })
    } else {
        row.style().border_widths.left = Some(px(LIST_BAR).into());
        row.rounded_sm().border_color(if highlighted {
            calm.ink
        } else {
            transparent_black()
        })
    };
    if highlighted {
        row.bg(calm.secondary_active)
    } else {
        row.hover(move |style| style.bg(wash))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use gpui_kit::{InteractiveElement, Styled, div, px, transparent_black};

    use super::{check_box, list_option, option_row, radio_circle};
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
    fn in_high_contrast_an_unavailable_glyph_is_grey_checked_or_not() {
        let tone = Calm::new(&Theme::default(), true).unavailable_tone();
        let grey: gpui_kit::Hsla = gpui_kit::rgb(0xA0A0A0).into();
        for checked in [false, true] {
            let mut radio = radio_circle(checked, false, &tone);
            assert_eq!(radio.style().border_color, Some(grey));
            let mut boxed = check_box(checked, false, &tone);
            assert_eq!(boxed.style().border_color, Some(grey));
        }
        let mut checked = check_box(true, false, &tone);
        assert_eq!(checked.style().background, Some(grey.into()));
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

    #[test]
    fn the_keyboard_row_of_a_list_has_a_stronger_fill_and_an_ink_bar_not_only_a_colour() {
        let calm = Calm::new(&Theme::default(), false);
        let mut keyboard = list_option(div().id("row"), true, &calm);
        assert_eq!(
            keyboard.style().background,
            Some(calm.secondary_active.into())
        );
        assert_eq!(keyboard.style().border_widths.left, Some(px(2.0).into()));
        assert_eq!(keyboard.style().border_widths.top, None);
        assert_eq!(keyboard.style().border_color, Some(calm.ink));
        let mut resting = list_option(div().id("row"), false, &calm);
        assert_eq!(resting.style().background, None);
        assert_eq!(resting.style().border_color, Some(transparent_black()));
    }

    #[test]
    fn in_high_contrast_the_keyboard_row_of_a_list_is_ringed_all_round_in_the_focus_colour() {
        let calm = Calm::new(&Theme::default(), true);
        let mut keyboard = list_option(div().id("row"), true, &calm);
        assert_eq!(keyboard.style().border_widths.top, Some(px(2.0).into()));
        assert_eq!(keyboard.style().border_color, Some(calm.focus_border));
    }

    #[test]
    fn a_focused_option_row_is_washed_and_in_high_contrast_filled_with_the_field_black() {
        let calm = Calm::new(&Theme::default(), false);
        let mut row = option_row(div().id("row"), true, &calm);
        assert_eq!(row.style().background, Some(calm.row_wash.into()));
        let high = Calm::new(&Theme::default(), true);
        let mut row = option_row(div().id("row"), true, &high);
        assert_eq!(row.style().background, Some(high.field_bg.into()));
    }
}
