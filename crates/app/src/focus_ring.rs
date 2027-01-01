use gpui_kit::component::FocusableExt;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, DispatchPhase, FocusHandle, Global, InteractiveElement, IntoElement, Keystroke,
    MouseDownEvent, Styled, Window, canvas,
};

use crate::calm::Calm;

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

// For a button that keeps its own focus handle. `focus_visible` would drop the line when the
// mouse only moves, and the component's own ring is half transparent.
pub(crate) fn keyboard_line(button: Button, cx: &App) -> Button {
    button
        .focus_ring(false)
        .when(keyboard_in_use(cx), |button| {
            let line = Calm::of(cx).inset_line();
            button.focus(move |style| style.shadow(line))
        })
}

pub(crate) fn keyboard_focus(handle: &FocusHandle, window: &Window, cx: &App) -> bool {
    handle.is_focused(window) && keyboard_in_use(cx)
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

// Counts the lines given to controls that draw them only while focused: gpui decides that when
// it paints, where a test cannot look.
#[cfg(test)]
thread_local! {
    static LINES_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn take_lines_given() -> usize {
    LINES_GIVEN.with(|given| given.replace(0))
}

#[cfg(test)]
pub(crate) fn note_line_given() {
    LINES_GIVEN.with(|given| given.set(given.get() + 1));
}
