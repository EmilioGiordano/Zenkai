#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Control,
    Separator,
}

const BUTTON_REM: f32 = 2.0;
const AUTOSUM_MENU_REM: f32 = 1.5;
const SEPARATOR_REM: f32 = 0.5;
const SEPARATOR_LINE_PX: f32 = 1.0;
const GAP_REM: f32 = 0.125;
const BAR_PADDING_REM: f32 = 1.0;
const MORE_REM: f32 = 2.0;
const PILL_REM: f32 = 7.0;

// The bar's controls and separators in the order it draws them. AutoSum is one control:
// its button and its menu arrow always sit together.
const BAR: [(&str, Slot); 45] = [
    ("new", Slot::Control),
    ("open", Slot::Control),
    ("save", Slot::Control),
    ("sep0", Slot::Separator),
    ("undo", Slot::Control),
    ("redo", Slot::Control),
    ("sep1", Slot::Separator),
    ("painter", Slot::Control),
    ("sep2", Slot::Separator),
    ("bold", Slot::Control),
    ("italic", Slot::Control),
    ("underline", Slot::Control),
    ("sep3", Slot::Separator),
    ("font-color", Slot::Control),
    ("fill-color", Slot::Control),
    ("borders", Slot::Control),
    ("sep4", Slot::Separator),
    ("align-left", Slot::Control),
    ("align-center", Slot::Control),
    ("align-right", Slot::Control),
    ("align-center-across-selection", Slot::Control),
    ("sep5", Slot::Separator),
    ("align-top", Slot::Control),
    ("align-middle", Slot::Control),
    ("align-bottom", Slot::Control),
    ("wrap", Slot::Control),
    ("shrink-to-fit", Slot::Control),
    ("orientation", Slot::Control),
    ("sep6", Slot::Separator),
    ("general", Slot::Control),
    ("increase", Slot::Control),
    ("decrease", Slot::Control),
    ("number", Slot::Control),
    ("currency", Slot::Control),
    ("percent", Slot::Control),
    ("date", Slot::Control),
    ("sep7", Slot::Separator),
    ("condfmt", Slot::Control),
    ("filter", Slot::Control),
    ("autosum", Slot::Control),
    ("chart", Slot::Control),
    ("sep8", Slot::Separator),
    ("zoom-out", Slot::Control),
    ("zoom-in", Slot::Control),
    ("theme", Slot::Control),
];

fn px(rem: f32, factor: f32) -> f32 {
    rem * 16.0 * factor
}

// The two colour pickers open their popup in place, so they never move to More.
fn pinned(id: &str) -> bool {
    id == "font-color" || id == "fill-color"
}

fn control_width(id: &str, slot: Slot, factor: f32) -> f32 {
    match (slot, id) {
        (Slot::Separator, _) => px(SEPARATOR_REM, factor) + SEPARATOR_LINE_PX,
        (Slot::Control, "autosum") => px(BUTTON_REM + GAP_REM + AUTOSUM_MENU_REM, factor),
        (Slot::Control, _) => px(BUTTON_REM, factor),
    }
}

// Which entries of a bar the toolbar draws: a separator only between two drawn controls and
// never beside another separator, so the width model and the bar agree on what is on screen.
pub(super) fn drawn(slots: &[(Slot, bool)]) -> Vec<bool> {
    let last_control = slots
        .iter()
        .rposition(|(slot, shown)| *slot == Slot::Control && *shown);
    let mut after_control = false;
    slots
        .iter()
        .enumerate()
        .map(|(index, (slot, shown))| match slot {
            Slot::Control if *shown => {
                after_control = true;
                true
            }
            Slot::Control => false,
            Slot::Separator => {
                let keep = after_control && last_control.is_some_and(|last| index < last);
                if keep {
                    after_control = false;
                }
                keep
            }
        })
        .collect()
}

// The bar's children are the drawn entries, a spacer, the pill when shown and More when
// something moved; the bar puts a gap between every pair of them.
fn bar_width(staying: usize, factor: f32, pill_shown: bool, more_shown: bool) -> f32 {
    let slots: Vec<(Slot, bool)> = BAR
        .iter()
        .enumerate()
        .map(|(index, (id, slot))| (*slot, index < staying || pinned(id)))
        .collect();
    let mut total = px(BAR_PADDING_REM, factor);
    let mut children = 1;
    for ((id, slot), keep) in BAR.iter().zip(drawn(&slots)) {
        if keep {
            total += control_width(id, *slot, factor);
            children += 1;
        }
    }
    if pill_shown {
        total += px(PILL_REM, factor);
        children += 1;
    }
    if more_shown {
        total += px(MORE_REM, factor);
        children += 1;
    }
    total + px(GAP_REM, factor) * (children - 1) as f32
}

// How many entries of the bar stay before the cut; the controls after it move to More.
fn cut(scale_percent: u32, window_px: f32, side_panels_px: f32, pill_shown: bool) -> usize {
    let factor = scale_percent as f32 / 100.0;
    let available = (window_px - side_panels_px).max(0.0);
    if bar_width(BAR.len(), factor, pill_shown, false) <= available {
        return BAR.len();
    }
    (0..BAR.len())
        .rev()
        .find(|staying| bar_width(*staying, factor, pill_shown, true) <= available)
        .unwrap_or(0)
}

pub(super) fn moved_controls(
    scale_percent: u32,
    window_px: f32,
    side_panels_px: f32,
    pill_shown: bool,
) -> Vec<&'static str> {
    let cut = cut(scale_percent, window_px, side_panels_px, pill_shown);
    BAR[cut..]
        .iter()
        .filter(|(id, slot)| *slot == Slot::Control && !pinned(id))
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
pub(super) fn movable_ids() -> Vec<&'static str> {
    BAR.iter()
        .filter(|(id, slot)| *slot == Slot::Control && !pinned(id))
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
pub(super) fn bar_ids() -> Vec<&'static str> {
    BAR.iter().map(|(id, _)| *id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROL: Slot = Slot::Control;
    const SEPARATOR: Slot = Slot::Separator;

    #[test]
    fn a_separator_needs_a_drawn_control_on_each_side() {
        let slots = [
            (SEPARATOR, false),
            (CONTROL, true),
            (SEPARATOR, false),
            (CONTROL, false),
            (SEPARATOR, false),
            (CONTROL, true),
            (SEPARATOR, false),
        ];
        assert_eq!(
            drawn(&slots),
            [false, true, true, false, false, true, false]
        );
    }

    #[test]
    fn separators_never_sit_side_by_side() {
        let slots = [
            (CONTROL, true),
            (SEPARATOR, false),
            (CONTROL, false),
            (SEPARATOR, false),
            (SEPARATOR, false),
            (CONTROL, true),
        ];
        assert_eq!(drawn(&slots), [true, true, false, false, false, true]);
    }

    #[test]
    fn the_real_bar_never_draws_a_stray_separator_at_any_cut() {
        for staying in 0..=BAR.len() {
            let slots: Vec<(Slot, bool)> = BAR
                .iter()
                .enumerate()
                .map(|(index, (id, slot))| (*slot, index < staying || pinned(id)))
                .collect();
            let kept: Vec<Slot> = BAR
                .iter()
                .zip(drawn(&slots))
                .filter(|(_, keep)| *keep)
                .map(|((_, slot), _)| *slot)
                .collect();
            assert_ne!(kept.first(), Some(&Slot::Separator), "{staying}");
            assert_ne!(kept.last(), Some(&Slot::Separator), "{staying}");
            assert!(
                kept.windows(2)
                    .all(|pair| pair != [Slot::Separator, Slot::Separator]),
                "{staying}"
            );
        }
    }

    #[test]
    fn nothing_moves_on_a_wide_window() {
        assert!(moved_controls(100, 4000.0, 248.0, false).is_empty());
    }

    #[test]
    fn wider_scales_and_the_pill_move_more() {
        let at = |percent: u32, pill: bool| moved_controls(percent, 1280.0, 0.0, pill).len();
        assert!(at(150, false) > at(100, false));
        assert!(at(100, true) > at(100, false));
    }

    #[test]
    fn what_stays_is_the_bar_up_to_the_cut_plus_the_pickers() {
        let moved = moved_controls(100, 1280.0, 248.0, false);
        let first = BAR.iter().position(|(id, _)| *id == moved[0]).unwrap();
        let expected: Vec<&str> = BAR[first..]
            .iter()
            .filter(|(id, slot)| *slot == Slot::Control && !pinned(id))
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(moved, expected);
    }

    #[test]
    fn the_width_is_what_the_bar_draws_counted_by_hand() {
        // 35 buttons of 32 px, AutoSum 58, 9 separators of 9, padding 16 and 45 gaps of 2.
        assert_eq!(bar_width(BAR.len(), 1.0, false, false), 1365.0);
        // At 200% with the first five entries staying: new, open, save, undo and the two
        // pickers, two separators, padding 32, the 224 px pill, More 64 and 10 gaps of 4.
        assert_eq!(
            bar_width(5, 2.0, true, true),
            6.0 * 64.0 + 2.0 * 17.0 + 32.0 + 224.0 + 64.0 + 40.0
        );
    }

    #[test]
    fn conditional_formatting_moves_to_more_with_the_sidebar_open_at_1280() {
        let open = moved_controls(100, 1280.0, 248.0, false);
        assert!(
            open.contains(&"condfmt") && open.contains(&"filter"),
            "{open:?}"
        );
        let hidden = moved_controls(100, 1280.0, 0.0, false);
        assert!(
            !hidden.contains(&"condfmt") && !hidden.contains(&"filter"),
            "{hidden:?}"
        );
    }

    #[test]
    fn the_overflow_at_1280_px_is_exact_at_every_scale() {
        // (percent, sidebar open, pill shown, first control that moved, how many moved)
        let cases: [(u32, bool, bool, &str, usize); 20] = [
            (100, false, false, "chart", 4),
            (100, false, true, "filter", 6),
            (100, true, false, "currency", 10),
            (100, true, true, "increase", 13),
            (125, false, false, "currency", 10),
            (125, false, true, "increase", 13),
            (125, true, false, "wrap", 17),
            (125, true, true, "align-top", 20),
            (150, false, false, "orientation", 15),
            (150, false, true, "align-bottom", 18),
            (150, true, false, "align-right", 22),
            (150, true, true, "borders", 25),
            (175, false, false, "align-bottom", 18),
            (175, false, true, "align-center-across-selection", 21),
            (175, true, false, "borders", 25),
            (175, true, true, "bold", 28),
            (200, false, false, "align-center-across-selection", 21),
            (200, false, true, "align-left", 24),
            (200, true, false, "bold", 28),
            (200, true, true, "redo", 30),
        ];
        for (percent, sidebar, pill, first, count) in cases {
            let side = if sidebar {
                248.0 * percent as f32 / 100.0
            } else {
                0.0
            };
            let moved = moved_controls(percent, 1280.0, side, pill);
            assert_eq!(moved.len(), count, "{percent} {sidebar} {pill}: {moved:?}");
            assert_eq!(
                moved.first().copied().unwrap_or(""),
                first,
                "{percent} {sidebar} {pill}"
            );
            assert!(!moved.contains(&"font-color") && !moved.contains(&"fill-color"));
        }
    }
}
