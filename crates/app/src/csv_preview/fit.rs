use super::columns::SAMPLE_ROWS;

pub const ROW_HEIGHT: f32 = 22.0;
pub const MIN_ROWS: usize = 4;
pub const MAX_ROWS: usize = 40;
const DEFAULT_HEIGHT: f32 = 734.0;
const DEFAULT_ROWS: usize = 12;

// How many sample rows a dialog of this height shows, and whether the part between the title
// and the footer is then taller than the room it has. `scale` is the interface scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub rows: usize,
    pub scrolls: bool,
}

pub fn fit(dialog_height: f32, scale: f32) -> Fit {
    let spare = (dialog_height / scale - DEFAULT_HEIGHT) / ROW_HEIGHT;
    let rows = (DEFAULT_ROWS as f32 + spare.floor()).clamp(MIN_ROWS as f32, MAX_ROWS as f32);
    Fit {
        rows: (rows as usize).min(SAMPLE_ROWS),
        scrolls: spare < -((DEFAULT_ROWS - MIN_ROWS) as f32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_height_shows_twelve_rows() {
        assert_eq!(
            fit(734.0, 1.0),
            Fit {
                rows: 12,
                scrolls: false
            }
        );
    }

    #[test]
    fn a_shorter_dialog_drops_rows_down_to_four_then_scrolls() {
        assert_eq!(fit(646.0, 1.0).rows, 8);
        assert_eq!(fit(558.0, 1.0).rows, 4);
        assert!(!fit(558.0, 1.0).scrolls);
        assert!(fit(520.0, 1.0).scrolls);
    }

    #[test]
    fn a_taller_dialog_shows_no_more_rows_than_the_sample_holds() {
        assert_eq!(fit(778.0, 1.0).rows, SAMPLE_ROWS);
        assert_eq!(fit(5000.0, 1.0).rows, SAMPLE_ROWS);
    }

    #[test]
    fn rows_follow_the_interface_scale() {
        assert_eq!(fit(917.5, 1.25).rows, 12);
    }
}
