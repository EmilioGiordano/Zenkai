use super::table::{HEADER_HEIGHT, SCROLLBAR_ROW, TABLE_BORDER};

pub const ROW_HEIGHT: f32 = 22.0;
pub const DEFAULT_ROWS: usize = 12;
const MIN_ROWS: usize = 4;
const MAX_ROWS: usize = 40;

// The header, the rows and the scrollbar row follow the interface scale; the 1px lines of the
// frame do not.
pub fn frame_height(rows: usize, scale: f32) -> f32 {
    (HEADER_HEIGHT + SCROLLBAR_ROW + rows as f32 * ROW_HEIGHT) * scale + TABLE_BORDER
}

// How many sample rows fit the height the blocks around the preview leave free.
pub fn rows_for(free_height: f32, scale: f32) -> usize {
    let fitting = ((free_height - frame_height(0, scale)) / (ROW_HEIGHT * scale)).floor();
    fitting.clamp(MIN_ROWS as f32, MAX_ROWS as f32) as usize
}

// Whether the part between the title and the footer needs to scroll even with the fewest rows.
pub fn scrolls(free_height: f32, scale: f32) -> bool {
    free_height < frame_height(MIN_ROWS, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_scales_everything_but_its_own_lines() {
        assert_eq!(frame_height(12, 1.0), 48.0 + 10.0 + 264.0 + 2.0);
        assert_eq!(frame_height(0, 1.5), 58.0 * 1.5 + 2.0);
        assert_eq!(frame_height(4, 2.0), (58.0 + 88.0) * 2.0 + 2.0);
    }

    #[test]
    fn the_free_height_of_the_default_dialog_shows_twelve_rows() {
        assert_eq!(rows_for(324.0, 1.0), 12);
        assert_eq!(rows_for(323.0, 1.0), 11);
        assert_eq!(rows_for(362.0, 1.0), 13);
    }

    #[test]
    fn the_rows_stay_between_four_and_forty() {
        assert_eq!(rows_for(-50.0, 1.0), 4);
        assert_eq!(rows_for(0.0, 1.5), 4);
        assert_eq!(rows_for(5000.0, 1.0), 40);
        assert_eq!(rows_for(5000.0, 1.5), 40);
    }

    #[test]
    fn the_row_count_follows_the_formula_at_both_scales() {
        for scale in [1.0_f32, 1.5] {
            for free in (0..1200).map(|step| step as f32 * 1.7) {
                let expected = (((free - (58.0 * scale + 2.0)) / (22.0 * scale)).floor())
                    .clamp(4.0, 40.0) as usize;
                assert_eq!(rows_for(free, scale), expected);
            }
        }
    }

    #[test]
    fn the_middle_scrolls_only_when_four_rows_do_not_fit() {
        assert!(!scrolls(frame_height(4, 1.0), 1.0));
        assert!(scrolls(frame_height(4, 1.0) - 0.5, 1.0));
        assert!(scrolls(frame_height(4, 1.5) - 0.5, 1.5));
        assert!(!scrolls(frame_height(4, 1.5), 1.5));
    }
}
