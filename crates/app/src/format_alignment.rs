use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use zenkai_types::{AlignmentSummary, HAlign, Rotation, Uniform, VAlign};

use crate::font_draft::Check;
use crate::format_font::Move;

// Whole degrees from -90 to 90. Both `.` and `,` parse as the decimal separator and the
// value rounds to the nearest whole degree, so `45,5` sets 46.
pub(crate) fn parse_degrees(text: &str) -> Option<i16> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    let rounded = value.round();
    ((-90.0..=90.0).contains(&rounded)).then_some(rounded as i16)
}

pub(crate) const H_OPTIONS: [HAlign; 5] = [
    HAlign::General,
    HAlign::Left,
    HAlign::Center,
    HAlign::Right,
    HAlign::CenterContinuous,
];
pub(crate) const V_OPTIONS: [VAlign; 3] = [VAlign::Top, VAlign::Center, VAlign::Bottom];

// What an arrow or page key does to the dial: Up and Right turn it one degree counterclockwise,
// Down and Left one clockwise, the page keys fifteen, always inside the half turn. While
// Vertical text is on the dial is dimmed and does not step.
pub(crate) fn stepped_degrees(key: Move, current: Option<i16>, stacked: bool) -> Option<i16> {
    let delta = match key {
        Move::Up | Move::Right => 1,
        Move::Down | Move::Left => -1,
        Move::PageUp => 15,
        Move::PageDown => -15,
        Move::Home | Move::End => return None,
    };
    if stacked {
        return None;
    }
    Some(current.unwrap_or(0).saturating_add(delta).clamp(-90, 90))
}

// The dial pivots on the left: 0 points right, +90 straight up, -90 straight down. Pointing
// left of the pivot clamps to the nearest end, since the dial only spans a half turn.
pub(crate) fn degrees_at(pivot: (f32, f32), point: (f32, f32)) -> i16 {
    let angle = (pivot.1 - point.1)
        .atan2(point.0 - pivot.0)
        .to_degrees()
        .round();
    angle.clamp(-90.0, 90.0) as i16
}

pub(crate) fn polar(pivot: (f32, f32), radius: f32, degrees: f32) -> (f32, f32) {
    let radians = degrees.to_radians();
    (
        pivot.0 + radius * radians.cos(),
        pivot.1 - radius * radians.sin(),
    )
}

// The `--needle` token of the mockups: amber on dark, olive on light, yellow in high contrast.
pub(crate) fn needle_rgb(dark: bool, high_contrast: bool) -> u32 {
    if high_contrast {
        0xFF_FF_00
    } else if dark {
        0xE6_B4_50
    } else {
        0x8A_6D_1B
    }
}

// What the Alignment tab opens with and what the user touched since. Only touched
// settings apply on OK, like the Font tab: blank and dashed controls change nothing.
pub(crate) struct AlignmentDraft {
    horizontal: Option<HAlign>,
    horizontal_touched: bool,
    vertical: Option<VAlign>,
    vertical_touched: bool,
    wrap: Option<bool>,
    wrap_touched: bool,
    shrink: Option<bool>,
    shrink_touched: bool,
    stacked: bool,
    stacked_open: bool,
    stacked_touched: bool,
    vertical_mixed: bool,
    pub(crate) degrees_touched: bool,
    // The degrees the field showed when Vertical text was checked, for unchecking.
    pub(crate) previous_degrees: Option<i16>,
}

impl AlignmentDraft {
    pub(crate) fn open(summary: Option<AlignmentSummary>) -> AlignmentDraft {
        let horizontal = summary.as_ref().and_then(|seen| match seen.horizontal {
            Uniform::Same(align) => Some(align),
            Uniform::Mixed => None,
        });
        let vertical = summary.as_ref().and_then(|seen| match seen.vertical {
            Uniform::Same(align) => Some(align),
            Uniform::Mixed => None,
        });
        let wrap = summary.as_ref().and_then(|seen| match seen.wrap {
            Uniform::Same(wrap) => Some(wrap),
            Uniform::Mixed => None,
        });
        let shrink = summary.as_ref().and_then(|seen| match seen.shrink {
            Uniform::Same(shrink) => Some(shrink),
            Uniform::Mixed => None,
        });
        let (degrees, stacked) = match summary.as_ref().map(|seen| &seen.rotation) {
            Some(Uniform::Same(Rotation::Degrees(angle))) => (Some(*angle), false),
            Some(Uniform::Same(Rotation::Stacked)) => (None, true),
            _ => (None, false),
        };
        // A kept file value opens unchecked like flat; only a mixed or unreadable
        // selection shows the dash.
        let vertical_mixed = !matches!(
            summary.as_ref().map(|seen| &seen.rotation),
            Some(Uniform::Same(_))
        );
        AlignmentDraft {
            horizontal,
            horizontal_touched: false,
            vertical,
            vertical_touched: false,
            wrap,
            wrap_touched: false,
            shrink,
            shrink_touched: false,
            stacked,
            stacked_open: stacked,
            stacked_touched: false,
            vertical_mixed,
            previous_degrees: degrees,
            degrees_touched: false,
        }
    }

    pub(crate) fn horizontal(&self) -> Option<HAlign> {
        self.horizontal
    }

    pub(crate) fn vertical(&self) -> Option<VAlign> {
        self.vertical
    }

    pub(crate) fn wrap_check(&self) -> Check {
        match self.wrap {
            Some(true) => Check::Checked,
            Some(false) => Check::Unchecked,
            None => Check::Mixed,
        }
    }

    pub(crate) fn shrink_check(&self) -> Check {
        match self.shrink {
            Some(true) => Check::Checked,
            Some(false) => Check::Unchecked,
            None => Check::Mixed,
        }
    }

    pub(crate) fn stacked(&self) -> bool {
        self.stacked
    }

    pub(crate) fn vertical_check(&self) -> Check {
        if self.stacked {
            Check::Checked
        } else if self.vertical_mixed {
            Check::Mixed
        } else {
            Check::Unchecked
        }
    }

    pub(crate) fn step_horizontal(&mut self, key: Move) {
        let current = self
            .horizontal
            .and_then(|align| H_OPTIONS.iter().position(|option| *option == align));
        if let Some(next) = stepped_option(current, H_OPTIONS.len(), key) {
            self.pick_horizontal(H_OPTIONS[next]);
        }
    }

    pub(crate) fn step_vertical(&mut self, key: Move) {
        let current = self
            .vertical
            .and_then(|align| V_OPTIONS.iter().position(|option| *option == align));
        if let Some(next) = stepped_option(current, V_OPTIONS.len(), key) {
            self.pick_vertical(V_OPTIONS[next]);
        }
    }

    pub(crate) fn pick_horizontal(&mut self, align: HAlign) {
        self.horizontal = Some(align);
        self.horizontal_touched = true;
    }

    pub(crate) fn pick_vertical(&mut self, align: VAlign) {
        self.vertical = Some(align);
        self.vertical_touched = true;
    }

    pub(crate) fn toggle_wrap(&mut self) {
        let wrap = !self.wrap.unwrap_or(false);
        self.wrap = Some(wrap);
        self.wrap_touched = true;
        if wrap {
            self.shrink = Some(false);
            self.shrink_touched = true;
        }
    }

    pub(crate) fn toggle_shrink(&mut self) {
        let shrink = !self.shrink.unwrap_or(false);
        self.shrink = Some(shrink);
        self.shrink_touched = true;
        if shrink {
            self.wrap = Some(false);
            self.wrap_touched = true;
        }
    }

    pub(crate) fn toggle_stacked(&mut self, degrees: Option<i16>) {
        if !self.stacked {
            self.previous_degrees = degrees;
        }
        self.stacked = !self.stacked;
        self.stacked_touched = true;
    }

    // The Degrees text only matters while Vertical text is off: hidden, it is not read.
    pub(crate) fn degrees_refused(&self, degrees: Option<i16>) -> bool {
        self.degrees_touched && !self.stacked && degrees.is_none()
    }

    pub(crate) fn changes(&self, degrees: Option<i16>) -> Vec<zenkai_types::StyleChange> {
        use zenkai_types::StyleChange;
        let mut changes = Vec::new();
        if self.horizontal_touched
            && let Some(align) = self.horizontal
        {
            changes.push(StyleChange::Align(align));
        }
        if self.vertical_touched
            && let Some(align) = self.vertical
        {
            changes.push(StyleChange::VAlign(align));
        }
        if self.wrap_touched
            && let Some(wrap) = self.wrap
        {
            changes.push(StyleChange::Wrap(wrap));
        }
        if self.shrink_touched
            && let Some(shrink) = self.shrink
        {
            changes.push(StyleChange::ShrinkToFit(shrink));
        }
        if self.stacked != self.stacked_open || (self.degrees_touched && !self.stacked) {
            if self.stacked {
                changes.push(StyleChange::Rotation(Rotation::Stacked));
            } else if let Some(angle) = degrees {
                changes.push(StyleChange::Rotation(if angle == 0 {
                    Rotation::Off
                } else {
                    Rotation::Degrees(angle)
                }));
            } else if self.stacked_touched {
                changes.push(StyleChange::Rotation(Rotation::Off));
            }
        }
        changes
    }
}

// Which dropdown list is open, if any; only one opens at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AlignList {
    Horizontal,
    Vertical,
}

// Arrows move through the open list like the font style list: a blank opens on
// the first choice going down and the last going up, and the ends stop.
fn stepped_option(current: Option<usize>, count: usize, key: Move) -> Option<usize> {
    match key {
        Move::Home | Move::PageUp => Some(0),
        Move::End | Move::PageDown => Some(count - 1),
        Move::Down => Some(current.map_or(0, |index| (index + 1).min(count - 1))),
        Move::Up => Some(current.map_or(count - 1, |index| index.saturating_sub(1))),
        Move::Left | Move::Right => None,
    }
}

pub(crate) struct AlignmentPane {
    pub(crate) draft: AlignmentDraft,
    pub(crate) degrees: Entity<InputState>,
    pub(crate) degrees_refused: bool,
    pub(crate) open: Option<AlignList>,
    pub(crate) horizontal_focus: FocusHandle,
    pub(crate) vertical_focus: FocusHandle,
    pub(crate) wrap_focus: FocusHandle,
    pub(crate) shrink_focus: FocusHandle,
    pub(crate) dial_focus: FocusHandle,
    pub(crate) dial_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) dial_dragging: bool,
    pub(crate) vertical_text_focus: FocusHandle,
}

#[cfg(test)]
mod tests {
    use zenkai_types::{AlignmentSummary, Rotation, Uniform};

    use super::{AlignmentDraft, degrees_at, needle_rgb, parse_degrees, polar, stepped_degrees};
    use crate::font_draft::Check;
    use crate::format_font::Move;

    #[test]
    fn degrees_parse_both_separators_and_round() {
        assert_eq!(parse_degrees("45"), Some(45));
        assert_eq!(parse_degrees("  -45  "), Some(-45));
        assert_eq!(parse_degrees("45,5"), Some(46));
        assert_eq!(parse_degrees("45.5"), Some(46));
        assert_eq!(parse_degrees("90"), Some(90));
        assert_eq!(parse_degrees("-90"), Some(-90));
        assert_eq!(parse_degrees(""), None);
        assert_eq!(parse_degrees("4x5"), None);
        assert_eq!(parse_degrees("91"), None);
        assert_eq!(parse_degrees("-91"), None);
    }

    #[test]
    fn untouched_settings_apply_nothing() {
        let draft = AlignmentDraft::open(None);
        assert!(draft.changes(None).is_empty());
        assert_eq!(draft.wrap_check(), Check::Mixed);
    }

    #[test]
    fn wrap_clears_shrink_in_the_same_step() {
        let mut draft = AlignmentDraft::open(None);
        draft.toggle_wrap();
        let changes = draft.changes(None);
        assert!(changes.contains(&zenkai_types::StyleChange::Wrap(true)));
        assert!(changes.contains(&zenkai_types::StyleChange::ShrinkToFit(false)));
    }

    #[test]
    fn stacked_applies() {
        let mut draft = AlignmentDraft::open(None);
        draft.toggle_stacked(Some(45));
        assert!(
            draft
                .changes(Some(45))
                .contains(&zenkai_types::StyleChange::Rotation(Rotation::Stacked))
        );
    }

    #[test]
    fn checking_then_unchecking_leaves_nothing_to_apply() {
        let mut draft = AlignmentDraft::open(None);
        draft.toggle_stacked(Some(45));
        draft.toggle_stacked(Some(45));
        assert!(draft.changes(Some(45)).is_empty());
    }

    #[test]
    fn unchecking_a_stacked_cell_restores_flat() {
        let summary = AlignmentSummary {
            horizontal: Uniform::Mixed,
            vertical: Uniform::Mixed,
            wrap: Uniform::Mixed,
            shrink: Uniform::Mixed,
            rotation: Uniform::Same(Rotation::Stacked),
        };
        let mut draft = AlignmentDraft::open(Some(summary));
        draft.toggle_stacked(None);
        assert!(
            draft
                .changes(None)
                .contains(&zenkai_types::StyleChange::Rotation(Rotation::Off))
        );
    }

    #[test]
    fn hidden_degrees_text_is_not_read_while_vertical_text_is_on() {
        let mut draft = AlignmentDraft::open(None);
        draft.degrees_touched = true;
        assert!(draft.degrees_refused(None));
        assert!(!draft.degrees_refused(Some(30)));
        draft.toggle_stacked(None);
        assert!(!draft.degrees_refused(None));
        draft.toggle_stacked(None);
        assert!(draft.degrees_refused(None));
    }

    #[test]
    fn untouched_degrees_are_never_refused() {
        let draft = AlignmentDraft::open(None);
        assert!(!draft.degrees_refused(None));
    }

    #[test]
    fn the_dial_reads_the_mouse_as_degrees_about_its_pivot() {
        let pivot = (30.0, 50.0);
        assert_eq!(degrees_at(pivot, (60.0, 50.0)), 0);
        assert_eq!(degrees_at(pivot, (30.0, 20.0)), 90);
        assert_eq!(degrees_at(pivot, (30.0, 80.0)), -90);
        assert_eq!(degrees_at(pivot, (60.0, 20.0)), 45);
        assert_eq!(degrees_at(pivot, (60.0, 80.0)), -45);
        assert_eq!(degrees_at(pivot, (0.0, 20.0)), 90);
        assert_eq!(degrees_at(pivot, (0.0, 80.0)), -90);
    }

    #[test]
    fn the_needle_sits_where_the_mouse_reads_it() {
        let pivot = (30.0, 50.0);
        for angle in [-90, -45, 0, 30, 90] {
            let tip = polar(pivot, 34.0, f32::from(angle));
            assert_eq!(degrees_at(pivot, tip), angle);
        }
        let (x, y) = polar(pivot, 10.0, 90.0);
        assert!((x - 30.0).abs() < 1e-3 && (y - 40.0).abs() < 1e-3);
    }

    #[test]
    fn the_needle_token_differs_by_theme_and_is_yellow_in_high_contrast() {
        assert_eq!(needle_rgb(true, false), 0xE6_B4_50);
        assert_eq!(needle_rgb(false, false), 0x8A_6D_1B);
        assert_eq!(needle_rgb(true, true), 0xFF_FF_00);
        assert_eq!(needle_rgb(false, true), 0xFF_FF_00);
    }

    #[test]
    fn the_dial_steps_by_the_deltas_the_keyboard_board_names() {
        let step = |key, from| stepped_degrees(key, from, false);
        assert_eq!(step(Move::Right, Some(10)), Some(11));
        assert_eq!(step(Move::Up, Some(10)), Some(11));
        assert_eq!(step(Move::Left, Some(10)), Some(9));
        assert_eq!(step(Move::Down, Some(10)), Some(9));
        assert_eq!(step(Move::PageUp, Some(10)), Some(25));
        assert_eq!(step(Move::PageDown, Some(10)), Some(-5));
        assert_eq!(step(Move::Right, None), Some(1));
        assert_eq!(step(Move::Home, Some(10)), None);
        assert_eq!(step(Move::End, Some(10)), None);
    }

    #[test]
    fn the_dial_stops_at_the_ends_of_the_half_turn() {
        assert_eq!(stepped_degrees(Move::Right, Some(90), false), Some(90));
        assert_eq!(stepped_degrees(Move::PageUp, Some(80), false), Some(90));
        assert_eq!(stepped_degrees(Move::Left, Some(-90), false), Some(-90));
        assert_eq!(stepped_degrees(Move::PageDown, Some(-80), false), Some(-90));
    }

    #[test]
    fn the_dial_does_not_step_while_vertical_text_is_on() {
        for key in [Move::Up, Move::Down, Move::Left, Move::Right, Move::PageUp] {
            assert_eq!(stepped_degrees(key, Some(10), true), None, "{key:?}");
        }
    }
}
