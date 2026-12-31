use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::activates_button;
use super::dialog_controls::{announce_disabled, toggled};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::keymap;

const HEIGHT: f32 = 30.0;
const COMPACT_HEIGHT: f32 = 26.0;
const MIN_WIDTH: f32 = 80.0;
const PADDING: f32 = 14.0;
const CHOICE_PADDING: f32 = 10.0;
const TEXT_SIZE: f32 = 13.0;
pub(crate) const ANSWER_GRACE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonLook {
    Standard,
    Primary,
    Compact,
    // The one action of a strip, a card or a bar, at the compact height.
    CompactPrimary,
    // The primary ones on a washed fill, which the gap of their focus ring takes.
    PrimaryOnWash,
    CompactPrimaryOnWash,
    // A compact button that holds a single glyph, such as a close mark.
    Square,
}

// The button the dialogs share: one quiet primary and neutral outlined buttons for the rest.
// One element owns the role, the label, the focus, the keys and the click, so a screen reader
// lands on a button that has a name.
pub(crate) fn dialog_button(
    id: &'static str,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    look: ButtonLook,
    context: (&Window, &App),
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    press_button(id, label, focus, look, context, move |window, cx| {
        window.dispatch_action(action(), cx)
    })
}

// The same button for a command that is not an action: the caller says what a press does.
pub(crate) fn press_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    look: ButtonLook,
    (window, cx): (&Window, &App),
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let ring = keyboard_focus(focus, window, cx);
    pressable(button_face(id, label, look, ring, &calm), focus, activate)
}

pub(crate) fn pressable(
    face: Stateful<Div>,
    focus: &FocusHandle,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let activate = Rc::new(activate);
    let on_click = activate.clone();
    face.track_focus(focus)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if activates_button(event) {
                activate(window, cx);
                cx.stop_propagation();
            }
        })
        .on_click(move |_, window, cx| on_click(window, cx))
}

// A button a click does not move the focus to, as the stock button does: the grid, or the
// field being edited, keeps it. It stays a Tab stop, and Enter and Space still press it.
pub(crate) fn in_place(button: Stateful<Div>) -> Stateful<Div> {
    button.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

// A button of a strip, a card or a bar: a Tab stop of its own, so a click never moves the
// focus and Enter and Space press it once the keyboard is on it.
pub(crate) fn bar_button(
    id: &'static str,
    label: impl Into<SharedString>,
    look: ButtonLook,
    window: &mut Window,
    cx: &mut App,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let focus = stop_of(id, window, cx);
    in_place(dialog_button(
        id,
        label,
        &focus,
        look,
        (&*window, &*cx),
        action,
    ))
    .key_context("BarButton")
    .debug_selector(|| id.to_string())
}

// A strip or a card can take the keyboard while the user is still pressing keys meant for the grid, so a
// button that grants something ignores Enter and Space until it has been up for a moment.
pub(crate) fn ignoring_early_keys<E: InteractiveElement>(button: E, shown_at: Instant) -> E {
    button.capture_key_down(move |event, _, cx| {
        let shown_for = cx
            .background_executor()
            .now()
            .saturating_duration_since(shown_at);
        if activates_button(event) && (event.is_held || shown_for < ANSWER_GRACE) {
            cx.stop_propagation();
        }
    })
}

// A bar button whose tooltip is its own label with the shortcut the command has right now.
pub(crate) fn shortcut_button(
    id: &'static str,
    label: &str,
    look: ButtonLook,
    window: &mut Window,
    cx: &mut App,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    let button = bar_button(id, label.to_owned(), look, window, cx, action);
    with_shortcut_tip(button, label, &*action(), cx)
}

// The tooltip that names a command with the shortcut it has right now.
pub(crate) fn with_shortcut_tip(
    button: Stateful<Div>,
    name: &str,
    action: &dyn Action,
    cx: &App,
) -> Stateful<Div> {
    let tip = keymap::labeled(cx, name, action);
    button.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
}

// A button that is only a click target: no Tab stop, no key and no focus, so the keyboard
// stays where it was and the command has its own shortcut.
pub(crate) fn click_button(
    id: &'static str,
    label: impl Into<SharedString>,
    look: ButtonLook,
    calm: &Calm,
    action: fn() -> Box<dyn Action>,
) -> Stateful<Div> {
    in_place(button_face(id, label, look, false, calm))
        .debug_selector(|| id.to_string())
        .on_click(move |_, window, cx| window.dispatch_action(action(), cx))
}

// What a press does when it changes the view that drew the button.
pub(crate) fn pressing<T: 'static>(
    cx: &Context<T>,
    run: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let listener = cx.listener(move |this, _: &(), window, cx| run(this, window, cx));
    move |window, cx| listener(&(), window, cx)
}

// The focus handle of a control drawn from data, which no field holds: it lives as long as an
// element with this id keeps being drawn.
pub(crate) fn stop_of(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}

// One choice in a row of them: the outline of a secondary button, and the chosen one filled
// with the neutral selection fill and led by a check mark, so the state never rests on the
// fill alone.
pub(crate) fn choice_button(
    id: impl Into<ElementId>,
    label: &str,
    chosen: bool,
    focus: &FocusHandle,
    (window, cx): (&Window, &App),
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let ring = keyboard_focus(focus, window, cx);
    let face = choice_surface(choice_shape(id, label, chosen), chosen, ring, &calm);
    pressable(face, focus, activate)
}

// Any element with an id, drawn as a choice among others: an outlined surface that the chosen
// one fills with the neutral selection fill.
pub(crate) fn choice_surface(
    face: Stateful<Div>,
    chosen: bool,
    ring: bool,
    calm: &Calm,
) -> Stateful<Div> {
    let (wash, border) = (calm.row_wash, calm.border_hover);
    let face = outlined(face.cursor_pointer(), ring, calm);
    if chosen {
        let fill = calm.secondary_active;
        chosen_fill(face, calm).hover(move |style| style.bg(fill).border_color(border))
    } else {
        face.hover(move |style| style.bg(wash).border_color(border))
    }
}

// A choice that cannot be made now: dimmed, no focus, no key and no click, and announced as
// disabled.
pub(crate) fn unavailable_choice(
    id: impl Into<ElementId>,
    label: &str,
    chosen: bool,
    calm: &Calm,
) -> Stateful<Div> {
    let tone = calm.unavailable_tone();
    let face = resting_secondary(choice_shape(id, label, chosen), &tone);
    let face = if chosen {
        chosen_fill(face, &tone)
    } else {
        face
    };
    announce_disabled(calm.unavailable(face))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn choice_shape(id: impl Into<ElementId>, label: &str, chosen: bool) -> Stateful<Div> {
    let shown = if chosen {
        format!("\u{2713} {label}")
    } else {
        label.to_string()
    };
    button_shape(id, shown, ButtonLook::Compact)
        .aria_label(label.to_string())
        .aria_toggled(toggled(chosen))
        .min_w_0()
        .px(rem_px(CHOICE_PADDING))
}

fn chosen_fill(face: Stateful<Div>, calm: &Calm) -> Stateful<Div> {
    face.bg(calm.secondary_active)
        .font_weight(FontWeight::SEMIBOLD)
}

// A button that does nothing, such as Back on the first step: a dimmed secondary button that
// takes no focus, no key and no click. It keeps its role and name so a screen reader still
// finds it, and says it is disabled.
pub(crate) fn disabled_dialog_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    look: ButtonLook,
    cx: &App,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    announce_disabled(calm.disabled_button(resting_secondary(button_shape(id, label, look), &calm)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn button_shape(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    look: ButtonLook,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let shape = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center();
    let shape = match look {
        ButtonLook::Standard | ButtonLook::Primary | ButtonLook::PrimaryOnWash => shape
            .h(rem_px(HEIGHT))
            .min_w(rem_px(MIN_WIDTH))
            .px(rem_px(PADDING)),
        ButtonLook::Compact | ButtonLook::CompactPrimary | ButtonLook::CompactPrimaryOnWash => {
            shape
                .h(rem_px(COMPACT_HEIGHT))
                .min_w(rem_px(MIN_WIDTH))
                .px(rem_px(PADDING))
        }
        ButtonLook::Square => shape.size(rem_px(COMPACT_HEIGHT)).flex_none(),
    };
    shape
        .rounded_md()
        .border_1()
        .text_size(rem_px(TEXT_SIZE))
        .whitespace_nowrap()
        .child(label)
}

pub(crate) fn button_face(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    look: ButtonLook,
    ring: bool,
    calm: &Calm,
) -> Stateful<Div> {
    let face = button_shape(id, label, look).cursor_pointer();
    match look {
        ButtonLook::Primary | ButtonLook::CompactPrimary => {
            primary(face, ring, calm.dialog_bg, calm)
        }
        ButtonLook::PrimaryOnWash | ButtonLook::CompactPrimaryOnWash => {
            primary(face, ring, calm.row_wash, calm)
        }
        ButtonLook::Standard | ButtonLook::Compact | ButtonLook::Square => {
            secondary(face, ring, calm)
        }
    }
}

fn primary(face: Stateful<Div>, ring: bool, surface: Hsla, calm: &Calm) -> Stateful<Div> {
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
    face.when(ring, |face| face.shadow(calm.gap_focus(surface)))
}

fn resting_secondary(face: Stateful<Div>, calm: &Calm) -> Stateful<Div> {
    face.font_weight(FontWeight::MEDIUM)
        .bg(calm.dialog_bg)
        .text_color(calm.ink)
        .border_color(calm.control_border)
        .shadow(calm.rest_shadow())
}

fn secondary(face: Stateful<Div>, ring: bool, calm: &Calm) -> Stateful<Div> {
    let (wash, hover_border) = (calm.row_wash, calm.border_hover);
    outlined(face, ring, calm).hover(move |style| style.bg(wash).border_color(hover_border))
}

// What every outlined button has but its hover, which GPUI lets a style set only once.
fn outlined(face: Stateful<Div>, ring: bool, calm: &Calm) -> Stateful<Div> {
    let active = calm.secondary_active;
    let face = resting_secondary(face, calm).active(move |style| style.bg(active));
    if ring {
        face.border_color(calm.keyboard_border())
            .shadow(calm.flush_focus())
    } else {
        face
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use gpui_kit::{InteractiveElement, Styled, div, rgb};

    use super::{
        ButtonLook, button_face, button_shape, choice_surface, resting_secondary,
        unavailable_choice,
    };
    use crate::calm::Calm;
    use crate::view::dialog_controls::take_disabled_announced;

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
        assert_eq!(rings(ButtonLook::CompactPrimary, true, &calm), Some(3));
    }

    #[test]
    fn the_gap_of_a_primary_ring_is_the_surface_under_the_button() {
        let mut calm = Calm::new(&Theme::default(), false);
        calm.dialog_bg = rgb(0x112233).into();
        calm.row_wash = rgb(0x445566).into();
        for (look, surface) in [
            (ButtonLook::Primary, calm.dialog_bg),
            (ButtonLook::CompactPrimary, calm.dialog_bg),
            (ButtonLook::PrimaryOnWash, calm.row_wash),
            (ButtonLook::CompactPrimaryOnWash, calm.row_wash),
        ] {
            let mut face = button_face("test-button", "OK", look, true, &calm);
            let gap = face
                .style()
                .box_shadow
                .as_ref()
                .and_then(|ring| ring.last());
            assert_eq!(gap.map(|gap| gap.color), Some(surface));
        }
    }

    #[test]
    fn no_button_is_ringed_unless_the_keyboard_focused_it() {
        let calm = Calm::new(&Theme::default(), false);
        assert_eq!(rings(ButtonLook::Primary, false, &calm), None);
        let secondary = rings(ButtonLook::Standard, false, &calm).unwrap_or(0);
        assert!(secondary <= 1, "a resting button has at most its soft lift");
    }

    #[test]
    fn the_chosen_choice_is_filled_with_the_neutral_selection_and_the_others_are_not() {
        let calm = Calm::new(&Theme::default(), false);
        let mut chosen = choice_surface(div().id("chosen"), true, false, &calm);
        assert_eq!(
            chosen.style().background,
            Some(calm.secondary_active.into())
        );
        let mut other = choice_surface(div().id("other"), false, false, &calm);
        assert_eq!(other.style().background, Some(calm.dialog_bg.into()));
    }

    #[test]
    fn a_choice_is_ringed_on_its_own_border_only_when_the_keyboard_is_on_it() {
        let calm = Calm::new(&Theme::default(), false);
        for chosen in [false, true] {
            let mut ringed = choice_surface(div().id("choice"), chosen, true, &calm);
            assert_eq!(ringed.style().box_shadow.as_ref().map(Vec::len), Some(2));
            assert_eq!(ringed.style().border_color, Some(calm.focus_border));
            let mut resting = choice_surface(div().id("choice"), chosen, false, &calm);
            let shadows = resting.style().box_shadow.as_ref().map_or(0, Vec::len);
            assert!(shadows <= 1, "{shadows}");
        }
    }

    #[test]
    fn an_unavailable_choice_is_dimmed_and_announced_as_disabled() {
        let calm = Calm::new(&Theme::default(), false);
        take_disabled_announced();
        let mut choice = unavailable_choice("choice", "1.5", false, &calm);
        assert_eq!(choice.style().opacity, Some(0.45));
        assert_eq!(take_disabled_announced(), 1);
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
