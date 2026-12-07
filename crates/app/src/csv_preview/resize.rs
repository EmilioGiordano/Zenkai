const DEFAULT_WIDTH: f32 = 920.0;
const DEFAULT_HEIGHT: f32 = 734.0;
const MIN_WIDTH: f32 = 760.0;
const MIN_HEIGHT: f32 = 640.0;
const WINDOW_MARGIN: f32 = 24.0;
const TALL_WINDOW: f32 = 768.0;
const TOP_TALL: f32 = 48.0;
const TOP_SHORT: f32 = 24.0;
const SCALE_TOLERANCE: f32 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dimensions {
    pub width: f32,
    pub height: f32,
}

const DEFAULT_SIZE: Dimensions = Dimensions {
    width: DEFAULT_WIDTH,
    height: DEFAULT_HEIGHT,
};

// A size the user chose, in pixels at the interface scale of 100 percent, and the scale it
// was chosen at: a size chosen at one scale says nothing about what is wanted at another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub size: Dimensions,
    pub scale: f32,
}

impl Choice {
    pub fn at_scale(choice: Option<Choice>, scale: f32) -> Option<Choice> {
        choice.filter(|chosen| (chosen.scale - scale).abs() < SCALE_TOLERANCE)
    }
}

// One direction of the dialog: free to move between two sizes, or fixed because the window
// has no room for the smallest size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    Free { min: f32, max: f32 },
    Locked { size: f32 },
}

impl Axis {
    fn between(min: f32, max: f32) -> Axis {
        if min < max {
            Axis::Free { min, max }
        } else {
            Axis::Locked { size: max.max(0.0) }
        }
    }

    pub fn is_free(self) -> bool {
        matches!(self, Axis::Free { .. })
    }

    pub fn clamp(self, wanted: f32) -> f32 {
        match self {
            Axis::Free { min, max } => wanted.clamp(min, max),
            Axis::Locked { size } => size,
        }
    }
}

// Where the dialog may sit in the window and how far each of its directions may go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub top: f32,
    pub width: Axis,
    pub height: Axis,
}

impl Frame {
    pub fn of(window: Dimensions, scale: f32) -> Frame {
        let top = if window.height >= TALL_WINDOW {
            TOP_TALL
        } else {
            TOP_SHORT
        };
        Frame {
            top,
            width: Axis::between(MIN_WIDTH * scale, window.width - 2.0 * WINDOW_MARGIN),
            height: Axis::between(MIN_HEIGHT * scale, window.height - top - WINDOW_MARGIN),
        }
    }

    pub fn size(&self, choice: Option<Choice>, scale: f32) -> Dimensions {
        let wanted = choice.map_or(DEFAULT_SIZE, |chosen| chosen.size);
        Dimensions {
            width: self.width.clamp(wanted.width * scale),
            height: self.height.clamp(wanted.height * scale),
        }
    }

    pub fn pointing(&self, handle: Handle) -> Option<Pointing> {
        let across = self.width.is_free() && handle.moves_width();
        let down = self.height.is_free() && handle.moves_height();
        match (across, down) {
            (true, true) if handle == Handle::BottomLeft => Some(Pointing::NorthEastSouthWest),
            (true, true) => Some(Pointing::NorthWestSouthEast),
            (true, false) => Some(Pointing::EastWest),
            (false, true) => Some(Pointing::NorthSouth),
            (false, false) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Left,
    Right,
    Bottom,
    BottomLeft,
    BottomRight,
}

impl Handle {
    pub const ALL: [Handle; 5] = [
        Handle::Left,
        Handle::Right,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::BottomRight,
    ];

    fn moves_width(self) -> bool {
        self != Handle::Bottom
    }

    fn moves_height(self) -> bool {
        self != Handle::Left && self != Handle::Right
    }

    // The dialog stays centred, so an edge that moves by a pixel moves the width by two.
    fn width_per_pixel(self) -> f32 {
        match self {
            Handle::Left | Handle::BottomLeft => -2.0,
            Handle::Right | Handle::BottomRight => 2.0,
            Handle::Bottom => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointing {
    EastWest,
    NorthSouth,
    NorthWestSouthEast,
    NorthEastSouthWest,
}

// A drag in progress. Every size is worked out from where the press happened, so the size
// follows the pointer back and forth across a limit without keeping any state of its own.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    handle: Handle,
    pressed_x: f32,
    pressed_y: f32,
    on_screen: Dimensions,
    before: Option<Choice>,
}

impl Drag {
    pub fn begin(
        handle: Handle,
        pressed: (f32, f32),
        on_screen: Dimensions,
        before: Option<Choice>,
    ) -> Drag {
        Drag {
            handle,
            pressed_x: pressed.0,
            pressed_y: pressed.1,
            on_screen,
            before,
        }
    }

    pub fn before(&self) -> Option<Choice> {
        self.before
    }

    // The size to keep with the pointer at `pointer`. A direction the handle does not move, or
    // that the window locks, keeps what was chosen before, so a window that grows back gives it
    // back.
    pub fn choice_at(&self, pointer: (f32, f32), frame: &Frame, scale: f32) -> Choice {
        let kept = self.before.map_or(DEFAULT_SIZE, |chosen| chosen.size);
        let width = if frame.width.is_free() && self.handle.moves_width() {
            let wanted =
                self.on_screen.width + self.handle.width_per_pixel() * (pointer.0 - self.pressed_x);
            frame.width.clamp(wanted) / scale
        } else {
            kept.width
        };
        let height = if frame.height.is_free() && self.handle.moves_height() {
            let wanted = self.on_screen.height + (pointer.1 - self.pressed_y);
            frame.height.clamp(wanted) / scale
        } else {
            kept.height
        };
        Choice {
            size: Dimensions { width, height },
            scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(width: f32, height: f32) -> Dimensions {
        Dimensions { width, height }
    }

    fn chosen(width: f32, height: f32, scale: f32) -> Choice {
        Choice {
            size: window(width, height),
            scale,
        }
    }

    #[test]
    fn the_default_size_is_920_by_734_in_a_roomy_window() {
        let frame = Frame::of(window(1600.0, 900.0), 1.0);
        assert_eq!(frame.top, 48.0);
        assert_eq!(frame.size(None, 1.0), window(920.0, 734.0));
    }

    #[test]
    fn the_default_size_follows_the_interface_scale_and_the_window() {
        let frame = Frame::of(window(1600.0, 1200.0), 1.25);
        assert_eq!(frame.size(None, 1.25), window(1150.0, 917.5));
        let squeezed = Frame::of(window(1000.0, 700.0), 1.0);
        assert_eq!(squeezed.top, 24.0);
        assert_eq!(squeezed.size(None, 1.0), window(920.0, 652.0));
    }

    #[test]
    fn a_window_under_the_minimum_locks_each_axis_on_its_own() {
        let frame = Frame::of(window(1600.0, 900.0), 1.5);
        assert_eq!(
            frame.width,
            Axis::Free {
                min: 1140.0,
                max: 1552.0
            }
        );
        assert_eq!(frame.height, Axis::Locked { size: 828.0 });
        assert!(frame.pointing(Handle::Left).is_some());
        assert_eq!(frame.pointing(Handle::Bottom), None);
        assert_eq!(
            frame.pointing(Handle::BottomRight),
            Some(Pointing::EastWest)
        );
    }

    #[test]
    fn a_window_too_small_for_both_minimums_has_no_handle_at_all() {
        let frame = Frame::of(window(800.0, 680.0), 1.0);
        assert!(
            Handle::ALL
                .iter()
                .all(|handle| frame.pointing(*handle).is_none())
        );
        assert_eq!(frame.size(None, 1.0), window(752.0, 632.0));
    }

    #[test]
    fn the_corners_point_across_the_diagonal_when_both_axes_are_free() {
        let frame = Frame::of(window(1600.0, 900.0), 1.0);
        assert_eq!(
            frame.pointing(Handle::BottomRight),
            Some(Pointing::NorthWestSouthEast)
        );
        assert_eq!(
            frame.pointing(Handle::BottomLeft),
            Some(Pointing::NorthEastSouthWest)
        );
        assert_eq!(frame.pointing(Handle::Left), Some(Pointing::EastWest));
        assert_eq!(frame.pointing(Handle::Bottom), Some(Pointing::NorthSouth));
    }

    #[test]
    fn a_chosen_size_is_clamped_to_the_window_without_being_overwritten() {
        let choice = chosen(1400.0, 800.0, 1.0);
        let small = Frame::of(window(1000.0, 900.0), 1.0);
        assert_eq!(small.size(Some(choice), 1.0), window(952.0, 800.0));
        let large = Frame::of(window(1600.0, 900.0), 1.0);
        assert_eq!(large.size(Some(choice), 1.0), window(1400.0, 800.0));
    }

    #[test]
    fn a_chosen_size_is_dropped_when_the_interface_scale_changes() {
        let choice = Some(chosen(1200.0, 700.0, 1.0));
        assert_eq!(Choice::at_scale(choice, 1.0), choice);
        assert_eq!(Choice::at_scale(choice, 1.25), None);
        assert_eq!(Choice::at_scale(None, 1.0), None);
    }

    fn drag(handle: Handle, frame: &Frame) -> Drag {
        Drag::begin(handle, (500.0, 300.0), frame.size(None, 1.0), None)
    }

    #[test]
    fn a_side_edge_moves_both_sides_so_it_stays_under_the_pointer() {
        let frame = Frame::of(window(1600.0, 900.0), 1.0);
        let right = drag(Handle::Right, &frame).choice_at((550.0, 300.0), &frame, 1.0);
        assert_eq!(right.size.width, 1020.0);
        assert_eq!(right.size.height, 734.0);
        let left = drag(Handle::Left, &frame).choice_at((450.0, 300.0), &frame, 1.0);
        assert_eq!(left.size.width, 1020.0);
        let inward = drag(Handle::Left, &frame).choice_at((520.0, 300.0), &frame, 1.0);
        assert_eq!(inward.size.width, 880.0);
    }

    #[test]
    fn the_bottom_edge_changes_only_the_height() {
        let frame = Frame::of(window(1600.0, 1000.0), 1.0);
        let moved = drag(Handle::Bottom, &frame).choice_at((900.0, 340.0), &frame, 1.0);
        assert_eq!(moved.size, window(920.0, 774.0));
    }

    #[test]
    fn a_corner_applies_the_rule_of_each_of_its_edges() {
        let frame = Frame::of(window(1600.0, 1000.0), 1.0);
        let right = drag(Handle::BottomRight, &frame).choice_at((530.0, 330.0), &frame, 1.0);
        assert_eq!(right.size, window(980.0, 764.0));
        let left = drag(Handle::BottomLeft, &frame).choice_at((470.0, 330.0), &frame, 1.0);
        assert_eq!(left.size, window(980.0, 764.0));
    }

    #[test]
    fn the_size_follows_the_pointer_back_across_a_limit() {
        let frame = Frame::of(window(1600.0, 900.0), 1.0);
        let held = drag(Handle::Right, &frame);
        assert_eq!(
            held.choice_at((100.0, 300.0), &frame, 1.0).size.width,
            760.0
        );
        assert_eq!(
            held.choice_at((421.0, 300.0), &frame, 1.0).size.width,
            762.0
        );
        assert_eq!(
            held.choice_at((5000.0, 300.0), &frame, 1.0).size.width,
            1552.0
        );
        assert_eq!(
            held.choice_at((540.0, 300.0), &frame, 1.0).size.width,
            1000.0
        );
    }

    #[test]
    fn a_locked_axis_ignores_the_drag_and_keeps_what_was_chosen() {
        let frame = Frame::of(window(1600.0, 900.0), 1.5);
        let before = Some(chosen(1000.0, 700.0, 1.5));
        let held = Drag::begin(
            Handle::BottomRight,
            (500.0, 300.0),
            frame.size(before, 1.5),
            before,
        );
        let moved = held.choice_at((520.0, 400.0), &frame, 1.5);
        assert_eq!(moved.size.height, 700.0);
        assert_eq!(moved.size.width, (1500.0 + 40.0) / 1.5);
        assert_eq!(moved.scale, 1.5);
    }

    #[test]
    fn a_size_is_stored_in_pixels_at_one_hundred_percent() {
        let frame = Frame::of(window(2400.0, 1700.0), 2.0);
        let held = Drag::begin(Handle::Bottom, (0.0, 0.0), frame.size(None, 2.0), None);
        let moved = held.choice_at((0.0, 100.0), &frame, 2.0);
        assert_eq!(moved.size.height, (1468.0 + 100.0) / 2.0);
        assert_eq!(moved.size.width, 920.0);
    }

    #[test]
    fn the_press_remembers_the_choice_to_come_back_to() {
        let frame = Frame::of(window(1600.0, 900.0), 1.0);
        let before = Some(chosen(1000.0, 700.0, 1.0));
        let held = Drag::begin(Handle::Right, (0.0, 0.0), frame.size(before, 1.0), before);
        assert_eq!(held.before(), before);
    }
}
