use gpui_kit::Modifiers;
use zenkai_types::{CellPos, Range};

const GRIP: f32 = 4.0;

// Whether the key that swaps copying and a series is held: Ctrl, or Option on macOS, where
// Control-click is a right click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillGesture {
    #[default]
    Plain,
    Toggled,
}

impl FillGesture {
    pub(crate) fn of(modifiers: &Modifiers) -> FillGesture {
        FillGesture::with_toggle_key(modifiers, cfg!(target_os = "macos"))
    }

    fn with_toggle_key(modifiers: &Modifiers, macos: bool) -> FillGesture {
        let held = if macos {
            modifiers.alt
        } else {
            modifiers.control
        };
        if held {
            FillGesture::Toggled
        } else {
            FillGesture::Plain
        }
    }
}

// What the pointer is doing at the fill handle, for the status bar to describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillFeedback {
    Hover,
    Dragging {
        source: Range,
        target: Range,
        gesture: FillGesture,
    },
}

pub(crate) fn on_handle(pointer: (f32, f32), corner: (f32, f32), zoom: f32) -> bool {
    let reach = GRIP * zoom;
    (pointer.0 - corner.0).abs() <= reach && (pointer.1 - corner.1).abs() <= reach
}

// The source grown toward the pointer along one axis: the one where the pointer is more
// cells past the source, vertical on a tie. A pointer inside the source changes nothing.
pub(crate) fn target_for(source: Range, pos: CellPos) -> Range {
    let (row, col) = (i64::from(pos.row.get()), i64::from(pos.col.get()));
    let below = row - i64::from(source.end.row.get());
    let above = i64::from(source.start.row.get()) - row;
    let right = col - i64::from(source.end.col.get());
    let left = i64::from(source.start.col.get()) - col;
    let vertical = below.max(above);
    let horizontal = right.max(left);
    if vertical <= 0 && horizontal <= 0 {
        source
    } else if vertical >= horizontal {
        if below > 0 {
            Range::new(source.start, CellPos::new(pos.row, source.end.col))
        } else {
            Range::new(CellPos::new(pos.row, source.start.col), source.end)
        }
    } else if right > 0 {
        Range::new(source.start, CellPos::new(source.end.row, pos.col))
    } else {
        Range::new(CellPos::new(source.start.row, pos.col), source.end)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;
    use zenkai_types::{ColIdx, RowIdx};

    use super::*;

    fn at(row: u32, col: u16) -> CellPos {
        CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
    }

    #[test]
    fn handle_is_grabbed_within_the_grip_of_the_corner() {
        assert!(on_handle((100.0, 50.0), (100.0, 50.0), 1.0));
        assert!(on_handle((103.9, 46.1), (100.0, 50.0), 1.0));
        assert!(!on_handle((104.5, 50.0), (100.0, 50.0), 1.0));
        assert!(!on_handle((100.0, 55.0), (100.0, 50.0), 1.0));
    }

    #[test]
    fn grip_follows_the_zoom() {
        assert!(on_handle((107.0, 50.0), (100.0, 50.0), 2.0));
        assert!(!on_handle((107.0, 50.0), (100.0, 50.0), 1.0));
    }

    #[test]
    fn dragging_below_extends_down_keeping_the_source_columns() {
        let source = Range::new(at(0, 0), at(1, 1));
        assert_eq!(target_for(source, at(5, 1)), Range::new(at(0, 0), at(5, 1)));
        assert_eq!(target_for(source, at(5, 3)), Range::new(at(0, 0), at(5, 1)));
    }

    #[test]
    fn the_axis_the_pointer_is_further_past_wins_and_a_tie_goes_down() {
        let source = Range::new(at(0, 0), at(1, 1));
        assert_eq!(target_for(source, at(5, 9)), Range::new(at(0, 0), at(1, 9)));
        assert_eq!(target_for(source, at(5, 5)), Range::new(at(0, 0), at(5, 1)));
    }

    #[test]
    fn dragging_above_or_left_grows_the_source_that_way() {
        let source = Range::new(at(4, 4), at(5, 5));
        assert_eq!(target_for(source, at(1, 5)), Range::new(at(1, 4), at(5, 5)));
        assert_eq!(target_for(source, at(5, 0)), Range::new(at(4, 0), at(5, 5)));
        assert_eq!(target_for(source, at(0, 2)), Range::new(at(0, 4), at(5, 5)));
        assert_eq!(target_for(source, at(3, 0)), Range::new(at(4, 0), at(5, 5)));
    }

    #[test]
    fn dragging_to_the_right_extends_right_keeping_the_source_rows() {
        let source = Range::new(at(0, 0), at(1, 1));
        assert_eq!(target_for(source, at(1, 4)), Range::new(at(0, 0), at(1, 4)));
    }

    #[test]
    fn the_toggle_key_is_control_except_on_macos_where_it_is_option() {
        let control = Modifiers::control();
        let option = Modifiers::alt();
        let none = Modifiers::default();
        assert_eq!(
            FillGesture::with_toggle_key(&control, false),
            FillGesture::Toggled
        );
        assert_eq!(
            FillGesture::with_toggle_key(&option, false),
            FillGesture::Plain
        );
        assert_eq!(
            FillGesture::with_toggle_key(&option, true),
            FillGesture::Toggled
        );
        assert_eq!(
            FillGesture::with_toggle_key(&control, true),
            FillGesture::Plain
        );
        assert_eq!(
            FillGesture::with_toggle_key(&none, false),
            FillGesture::Plain
        );
        assert_eq!(
            FillGesture::with_toggle_key(&none, true),
            FillGesture::Plain
        );
    }

    #[test]
    fn dragging_inside_the_source_changes_nothing() {
        let source = Range::new(at(2, 2), at(3, 3));
        assert_eq!(target_for(source, at(3, 3)), source);
        assert_eq!(target_for(source, at(2, 2)), source);
    }
}
