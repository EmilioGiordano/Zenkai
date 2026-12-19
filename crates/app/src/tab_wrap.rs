use gpui_kit::*;

use crate::pane_cycle::Step;

const MOST_STOPS: usize = 512;

// Tab and Shift+Tab inside a pane: past its last stop the focus wraps to its first, and past
// its first to its last, instead of walking out into the next pane.
pub(crate) fn step_within(container: &FocusHandle, step: Step, window: &mut Window, cx: &mut App) {
    match step {
        Step::Next => window.focus_next(cx),
        Step::Previous => window.focus_prev(cx),
    }
    if container.contains_focused(window, cx) {
        return;
    }
    match step {
        Step::Next => focus_first(container, window, cx),
        Step::Previous => focus_last(container, window, cx),
    }
}

// A container that is not a stop of its own sits before its children in the tab order, so
// the stop after it is the first inside.
pub(crate) fn focus_first(container: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(container, cx);
    if !container.tab_stop {
        window.focus_next(cx);
    }
}

pub(crate) fn focus_last(container: &FocusHandle, window: &mut Window, cx: &mut App) {
    focus_first(container, window, cx);
    let Some(first) = window.focused(cx) else {
        return;
    };
    let mut last = first.clone();
    for _ in 0..MOST_STOPS {
        window.focus_next(cx);
        match window.focused(cx) {
            Some(now) if container.contains_focused(window, cx) && now != first && now != last => {
                last = now;
            }
            _ => break,
        }
    }
    window.focus(&last, cx);
}
