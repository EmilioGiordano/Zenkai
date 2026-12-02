#[derive(Clone, Copy, Debug, PartialEq)]
struct Fixed {
    id: &'static str,
    rem: f32,
    separator: bool,
}

const BUTTON_REM: f32 = 2.0;
const AUTOSUM_MENU_REM: f32 = 1.5;
const SEPARATOR_REM: f32 = 0.5;
const SEPARATOR_LINE_PX: f32 = 1.0;
const GAP_REM: f32 = 0.125;
const BAR_PADDING_REM: f32 = 1.0;
const MORE_REM: f32 = 2.0;
const PILL_REM: f32 = 7.0;

fn fixed_controls() -> Vec<Fixed> {
    let button = |id: &'static str| Fixed {
        id,
        rem: BUTTON_REM,
        separator: false,
    };
    vec![
        button("new"),
        button("open"),
        button("save"),
        Fixed {
            id: "sep0",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("undo"),
        button("redo"),
        Fixed {
            id: "sep1",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("painter"),
        Fixed {
            id: "sep2",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("bold"),
        button("italic"),
        button("underline"),
        Fixed {
            id: "sep3",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("font-color"),
        button("fill-color"),
        button("borders"),
        Fixed {
            id: "sep4",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("align-left"),
        button("align-center"),
        button("align-right"),
        button("align-center-across-selection"),
        Fixed {
            id: "sep5",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("align-top"),
        button("align-middle"),
        button("align-bottom"),
        button("wrap"),
        button("shrink-to-fit"),
        Fixed {
            id: "sep6",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("general"),
        button("increase"),
        button("decrease"),
        button("number"),
        button("currency"),
        button("percent"),
        button("date"),
        Fixed {
            id: "sep7",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("condfmt"),
        button("filter"),
        button("autosum"),
        Fixed {
            id: "autosum-menu",
            rem: AUTOSUM_MENU_REM,
            separator: false,
        },
        button("chart"),
        Fixed {
            id: "sep8",
            rem: SEPARATOR_REM,
            separator: true,
        },
        button("zoom-out"),
        button("zoom-in"),
        button("theme"),
    ]
}

fn px(rem: f32, factor: f32) -> f32 {
    rem * 16.0 * factor
}

// The two colour pickers open their popup in place, so they never move to More.
fn pinned(id: &str) -> bool {
    id == "font-color" || id == "fill-color"
}

pub fn toolbar_available(window_px: f32, sidebar_px: f32) -> f32 {
    (window_px - sidebar_px).max(0.0)
}

pub fn moved_controls(
    scale_percent: u32,
    window_px: f32,
    sidebar_px: f32,
    pill_shown: bool,
) -> Vec<&'static str> {
    let factor = scale_percent as f32 / 100.0;
    let fixed = fixed_controls();
    let widths: Vec<f32> = fixed
        .iter()
        .map(|item| {
            px(item.rem, factor)
                + if item.separator {
                    SEPARATOR_LINE_PX
                } else {
                    0.0
                }
        })
        .collect();
    let gap = px(GAP_REM, factor);
    let padding = px(BAR_PADDING_REM, factor);
    let pill = if pill_shown {
        px(PILL_REM, factor)
    } else {
        0.0
    };
    let more = px(MORE_REM, factor);
    let available = toolbar_available(window_px, sidebar_px);
    // What the bar shows for a boundary: everything before it, plus the pinned pickers
    // past it, which never move.
    let shown_width = |staying: usize| {
        let mut total = padding + pill;
        let mut count = 0;
        let mut add = |index: usize| {
            total += widths[index] + gap;
            count += 1;
        };
        for index in 0..staying {
            add(index);
        }
        for (index, item) in fixed.iter().enumerate().skip(staying) {
            if pinned(item.id) {
                add(index);
            }
        }
        if count > 0 {
            total -= gap;
        }
        total
    };
    if shown_width(fixed.len()) <= available {
        return Vec::new();
    }
    let mut staying = fixed.len();
    while staying > 0 && shown_width(staying) + gap + more > available {
        staying -= 1;
        while staying > 0 && fixed[staying].separator {
            staying -= 1;
        }
    }
    fixed[staying..]
        .iter()
        .filter(|item| !item.separator && !pinned(item.id))
        .map(|item| item.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_overflow_on_a_wide_window() {
        assert!(moved_controls(100, 4000.0, 248.0, false).is_empty());
    }

    #[test]
    fn the_interface_pill_never_moves() {
        for percent in [100, 110, 150, 200] {
            let moved = moved_controls(percent, 1280.0, 248.0 * percent as f32 / 100.0, true);
            assert!(!moved.contains(&"pill"), "{percent}");
        }
    }

    #[test]
    fn the_pinned_pickers_never_move() {
        for percent in [100, 150, 200] {
            let moved = moved_controls(percent, 1280.0, 496.0, true);
            assert!(!moved.contains(&"font-color"), "{percent}");
            assert!(!moved.contains(&"fill-color"), "{percent}");
        }
    }

    #[test]
    fn moved_controls_are_a_suffix_of_the_toolbar_order() {
        let moved = moved_controls(100, 1280.0, 248.0, false);
        let order: Vec<&str> = fixed_controls()
            .iter()
            .filter(|item| !item.separator && !pinned(item.id))
            .map(|item| item.id)
            .collect();
        let positions: Vec<usize> = moved
            .iter()
            .map(|id| order.iter().position(|item| item == id).unwrap())
            .collect();
        assert!(!positions.is_empty());
        assert_eq!(*positions.iter().max().unwrap(), order.len() - 1);
        let mut sorted = positions.clone();
        sorted.sort_unstable();
        assert_eq!(positions, sorted);
    }

    #[test]
    fn narrow_windows_move_more_than_wide_ones() {
        let narrow = moved_controls(100, 1280.0, 248.0, false).len();
        let wide = moved_controls(100, 2000.0, 248.0, false).len();
        assert!(narrow > wide);
    }

    #[test]
    fn conditional_formatting_hides_with_the_sidebar_but_shows_without_it_at_1280() {
        let open = moved_controls(100, 1280.0, 248.0, false);
        assert!(open.contains(&"condfmt"), "{open:?}");
        assert!(open.contains(&"filter"), "{open:?}");
        let hidden = moved_controls(100, 1280.0, 0.0, false);
        assert!(!hidden.contains(&"condfmt"), "{hidden:?}");
        assert!(!hidden.contains(&"filter"), "{hidden:?}");
    }
}
