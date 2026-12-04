use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::activates_button;
use crate::calm::Calm;
use crate::focus_ring::{flush_ring, gap_ring, keyboard_focus};
use crate::interface_scale::rem_px;

const HEIGHT: f32 = 30.0;
const COMPACT_HEIGHT: f32 = 26.0;
const MIN_WIDTH: f32 = 80.0;
const PADDING: f32 = 14.0;
const TEXT_SIZE: f32 = 13.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonLook {
    Standard,
    Primary,
    Compact,
}

// The button the dialogs share: one quiet primary and neutral outlined buttons for the rest.
// The wrapper owns the focus so Tab, Enter and Space reach it; the face draws the focus ring
// around the border it already has.
pub(super) fn dialog_button(
    (id, button_id): (&'static str, &'static str),
    label: &'static str,
    focus: &FocusHandle,
    look: ButtonLook,
    (window, theme, cx): (&Window, &Theme, &App),
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let calm = Calm::of(theme, cx);
    let ring = keyboard_focus(focus, window, cx);
    div()
        .id(id)
        .track_focus(focus)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if activates_button(event) {
                window.dispatch_action(action(), cx);
                cx.stop_propagation();
            }
        })
        .child(
            button_face(button_id, label, look, ring, &calm)
                .on_click(move |_, window, cx| window.dispatch_action(action(), cx)),
        )
}

fn button_face(
    id: &'static str,
    label: &'static str,
    look: ButtonLook,
    ring: bool,
    calm: &Calm,
) -> Stateful<Div> {
    let face = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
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
        .cursor_pointer()
        .child(label);
    if look == ButtonLook::Primary {
        primary(face, ring, calm)
    } else {
        secondary(face, ring, calm)
    }
}

fn primary(face: Stateful<Div>, ring: bool, calm: &Calm) -> Stateful<Div> {
    let (hover, active, background, text, ink) = (
        calm.primary_hover,
        calm.primary_active,
        calm.primary_bg,
        calm.primary_fg,
        calm.ink,
    );
    let high_contrast = calm.high_contrast;
    let face = face
        .font_weight(FontWeight::SEMIBOLD)
        .bg(background)
        .border_color(background)
        .text_color(text)
        .hover(move |style| {
            if high_contrast {
                style.bg(hover).text_color(ink)
            } else {
                style.bg(hover).border_color(hover)
            }
        })
        .active(move |style| style.bg(active).border_color(active));
    face.when(ring, |face| face.shadow(gap_ring(calm, calm.dialog_bg)))
}

fn secondary(face: Stateful<Div>, ring: bool, calm: &Calm) -> Stateful<Div> {
    let (wash, hover_border, active) = (calm.row_wash, calm.border_hover, calm.secondary_active);
    let face = face
        .font_weight(FontWeight::MEDIUM)
        .bg(calm.dialog_bg)
        .text_color(calm.ink)
        .hover(move |style| style.bg(wash).border_color(hover_border))
        .active(move |style| style.bg(active));
    if ring {
        let border = if calm.high_contrast {
            calm.control_border
        } else {
            calm.focus_border
        };
        face.border_color(border).shadow(flush_ring(calm))
    } else {
        face.border_color(calm.control_border)
            .shadow(calm.rest_shadow())
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Styled;
    use gpui_kit::component::Theme;

    use super::{ButtonLook, button_face};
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
}
