use gpui_kit::component::Theme;
use gpui_kit::{
    App, BoxShadow, DispatchPhase, FocusHandle, Global, Hsla, IntoElement, Keystroke,
    MouseDownEvent, Styled, Window, canvas, px,
};

use crate::contrast::readable;

const LINE: f32 = 1.0;
const LINE_CONTRAST: f32 = 3.0;
const MODIFIER_KEYS: [&str; 5] = ["shift", "control", "alt", "platform", "function"];

// Whether the last thing the user did was press a key or a mouse button. A mouse move
// changes nothing: the ring answers to keyboard use, not to where the pointer rests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum InputMode {
    Keyboard,
    #[default]
    Pointer,
}

impl Global for InputMode {}

// Keystrokes are intercepted before key bindings run: Tab, Enter and every shortcut are
// actions, and a key handler on a view never sees a key an action has consumed.
pub(crate) fn init(cx: &mut App) {
    cx.set_global(InputMode::Pointer);
    cx.intercept_keystrokes(|event, window, cx| {
        if !is_modifier_only(&event.keystroke) {
            switch_to(InputMode::Keyboard, window, cx);
        }
    })
    .detach();
}

// Registered on the window rather than on the root `div`: a root listener is skipped
// while an occluding dialog is under the pointer, and a click there must hide the ring.
pub(crate) fn pointer_listener() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    switch_to(InputMode::Pointer, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

fn is_modifier_only(keystroke: &Keystroke) -> bool {
    MODIFIER_KEYS.contains(&keystroke.key.as_str())
}

pub(crate) fn switch_to(mode: InputMode, window: &mut Window, cx: &mut App) {
    if *cx.global::<InputMode>() != mode {
        cx.set_global(mode);
        window.refresh();
    }
}

pub(crate) fn input_mode(cx: &App) -> InputMode {
    *cx.global::<InputMode>()
}

pub(crate) fn keyboard_in_use(cx: &App) -> bool {
    input_mode(cx) == InputMode::Keyboard
}

pub(crate) fn keyboard_focus(handle: &FocusHandle, window: &Window, cx: &App) -> bool {
    handle.is_focused(window) && keyboard_in_use(cx)
}

// A line this thin has to be seen on every palette, so the theme's ring colour is pulled
// toward the foreground until it reads against the dialog background and, because some
// controls (Format Cells fields, the toolbar) sit on the sheet background, against that too.
pub(crate) fn line_color(theme: &Theme) -> Hsla {
    let on_popover = readable(theme.ring, theme.popover, theme.foreground, LINE_CONTRAST);
    readable(
        on_popover,
        theme.background,
        theme.foreground,
        LINE_CONTRAST,
    )
}

// Counts the rings a frame asked for, so a test reads what render drew and not what a
// predicate says it should draw.
#[cfg(test)]
thread_local! {
    static RINGS_DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn take_rings_drawn() -> usize {
    RINGS_DRAWN.with(|drawn| drawn.replace(0))
}

#[cfg(test)]
pub(crate) fn note_ring_drawn() {
    RINGS_DRAWN.with(|drawn| drawn.set(drawn.get() + 1));
}

fn layer(color: Hsla, reach: f32) -> BoxShadow {
    BoxShadow::new(px(0.0), px(0.0), color).spread_radius(px(reach))
}

// The same line for an element with no room around it, such as a list row: drawn inside
// its edge.
pub(crate) fn inset_focus_ring(theme: &Theme) -> Vec<BoxShadow> {
    #[cfg(test)]
    note_ring_drawn();
    vec![layer(line_color(theme), LINE).inset()]
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use gpui_kit::{Hsla, px, rgb};

    use super::{inset_focus_ring, line_color};

    #[test]
    fn a_ring_colour_that_vanishes_into_the_sheet_background_is_pulled_away_from_it_too() {
        let mut theme = Theme::default();
        let white: Hsla = rgb(0xFFFFFF).into();
        theme.popover = rgb(0x202020).into();
        theme.background = white;
        theme.foreground = rgb(0x000000).into();
        theme.ring = rgb(0xF0F0F0).into();
        let color = line_color(&theme);
        assert!(crate::contrast::ratio(color, theme.popover) >= 3.0 - 0.05);
        assert!(crate::contrast::ratio(color, theme.background) >= 3.0 - 0.05);
    }

    #[test]
    fn the_inset_ring_is_one_line_inside_the_edge() {
        let theme = Theme::default();
        let layers = inset_focus_ring(&theme);
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].spread_radius, px(1.0));
        assert_eq!(layers[0].color, line_color(&theme));
        assert!(layers[0].inset);
    }

    #[test]
    fn a_ring_colour_that_vanishes_into_the_dialog_falls_back_toward_the_foreground() {
        let mut theme = Theme::default();
        theme.popover = rgb(0xFFFFFF).into();
        theme.foreground = rgb(0x000000).into();
        theme.ring = theme.popover;
        let color = line_color(&theme);
        assert_ne!(color, theme.popover);
        assert!(crate::contrast::ratio(color, theme.popover) >= 3.0 - 0.05);
    }
}
