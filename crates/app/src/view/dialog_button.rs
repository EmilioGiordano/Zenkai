use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::activates_button;
use super::dialog_controls::announce_disabled;
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;

const HEIGHT: f32 = 30.0;
const COMPACT_HEIGHT: f32 = 26.0;
const MIN_WIDTH: f32 = 80.0;
const PADDING: f32 = 14.0;
const TEXT_SIZE: f32 = 13.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonLook {
    Standard,
    Primary,
    Compact,
}

// The button the dialogs share: one quiet primary and neutral outlined buttons for the rest.
// One element owns the role, the label, the focus, the keys and the click, so a screen reader
// lands on a button that has a name.
pub(crate) fn dialog_button(
    id: &'static str,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    look: ButtonLook,
    (window, cx): (&Window, &App),
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let ring = keyboard_focus(focus, window, cx);
    button_face(id, label, look, ring, &calm)
        .track_focus(focus)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if activates_button(event) {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
}

// A button that does nothing, such as Back on the first step: a dimmed secondary button that
// takes no focus, no key and no click. It keeps its role and name so a screen reader still
// finds it, and says it is disabled.
pub(crate) fn disabled_dialog_button(
    id: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    announce_disabled(calm.disabled_button(resting_secondary(
        button_shape(id, label, ButtonLook::Standard),
        &calm,
    )))
    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn button_shape(
    id: &'static str,
    label: impl Into<SharedString>,
    look: ButtonLook,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .h(rem_px(if look == ButtonLook::Compact {
            COMPACT_HEIGHT
        } else {
            HEIGHT
        }))
        .min_w(rem_px(MIN_WIDTH))
        .px(rem_px(PADDING))
        .rounded_md()
        .border_1()
        .text_size(rem_px(TEXT_SIZE))
        .whitespace_nowrap()
        .child(label)
}

pub(crate) fn button_face(
    id: &'static str,
    label: impl Into<SharedString>,
    look: ButtonLook,
    ring: bool,
    calm: &Calm,
) -> Stateful<Div> {
    let face = button_shape(id, label, look).cursor_pointer();
    if look == ButtonLook::Primary {
        primary(face, ring, calm)
    } else {
        secondary(face, ring, calm)
    }
}

fn primary(face: Stateful<Div>, ring: bool, calm: &Calm) -> Stateful<Div> {
    let (hover, active, background, text) = (
        calm.primary_hover,
        calm.primary_active,
        calm.primary_bg,
        calm.primary_fg,
    );
    let (hover_text, high_contrast) = (calm.primary_hover_label(), calm.high_contrast);
    let face = face
        .font_weight(FontWeight::SEMIBOLD)
        .bg(background)
        .border_color(background)
        .text_color(text)
        .hover(move |style| {
            if high_contrast {
                style.bg(hover).text_color(hover_text)
            } else {
                style.bg(hover).border_color(hover)
            }
        })
        .active(move |style| style.bg(active).border_color(active).text_color(text));
    face.when(ring, |face| face.shadow(calm.gap_focus(calm.dialog_bg)))
}

fn resting_secondary(face: Stateful<Div>, calm: &Calm) -> Stateful<Div> {
    face.font_weight(FontWeight::MEDIUM)
        .bg(calm.dialog_bg)
        .text_color(calm.ink)
        .border_color(calm.control_border)
        .shadow(calm.rest_shadow())
}

fn secondary(face: Stateful<Div>, ring: bool, calm: &Calm) -> Stateful<Div> {
    let (wash, hover_border, active) = (calm.row_wash, calm.border_hover, calm.secondary_active);
    let face = resting_secondary(face, calm)
        .hover(move |style| style.bg(wash).border_color(hover_border))
        .active(move |style| style.bg(active));
    if ring {
        face.border_color(calm.keyboard_border())
            .shadow(calm.flush_focus())
    } else {
        face
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Styled;
    use gpui_kit::component::Theme;

    use super::{ButtonLook, button_face, button_shape, resting_secondary};
    use crate::calm::Calm;

    fn rings(look: ButtonLook, ring: bool, calm: &Calm) -> Option<usize> {
        let mut face = button_face("test-button", "OK", look, ring, calm);
        face.style().box_shadow.as_ref().map(Vec::len)
    }

    #[test]
    fn a_focused_primary_button_is_ringed_with_a_gap_and_a_secondary_one_on_its_border() {
        let calm = Calm::new(&Theme::default(), false);
        assert_eq!(rings(ButtonLook::Primary, true, &calm), Some(3));
        assert_eq!(rings(ButtonLook::Standard, true, &calm), Some(2));
        assert_eq!(rings(ButtonLook::Compact, true, &calm), Some(2));
    }

    #[test]
    fn no_button_is_ringed_unless_the_keyboard_focused_it() {
        let calm = Calm::new(&Theme::default(), false);
        assert_eq!(rings(ButtonLook::Primary, false, &calm), None);
        let secondary = rings(ButtonLook::Standard, false, &calm).unwrap_or(0);
        assert!(secondary <= 1, "a resting button has at most its soft lift");
    }

    #[test]
    fn a_disabled_button_is_a_secondary_one_at_forty_percent_with_no_ring() {
        let calm = Calm::new(&Theme::default(), false);
        let mut button = calm.disabled_button(resting_secondary(
            button_shape("test-button", "Back", ButtonLook::Standard),
            &calm,
        ));
        assert_eq!(button.style().opacity, Some(0.40));
        assert_eq!(button.style().border_color, Some(calm.control_border));
        let rings = button.style().box_shadow.as_ref().map_or(0, Vec::len);
        assert!(rings <= 1, "{rings}");
    }

    #[test]
    fn in_high_contrast_a_disabled_button_keeps_full_strength_and_greys_its_line_and_text() {
        let calm = Calm::new(&Theme::default(), true);
        let mut button = calm.disabled_button(resting_secondary(
            button_shape("test-button", "Back", ButtonLook::Standard),
            &calm,
        ));
        assert_eq!(button.style().opacity, None);
        assert_eq!(
            button.style().border_color,
            Some(gpui_kit::rgb(0xA0A0A0).into())
        );
    }
}
