use std::ops::Range;

use crate::grid::Direction;

pub(crate) fn line_start(text: &str, caret: usize) -> usize {
    text[..caret].rfind('\n').map_or(0, |at| at + 1)
}

pub(crate) fn line_end(text: &str, caret: usize) -> usize {
    text[caret..].find('\n').map_or(text.len(), |at| caret + at)
}

pub(crate) fn line_index(text: &str, caret: usize) -> usize {
    text[..caret].matches('\n').count()
}

// The lines an editor with room for `room` of them shows: from the first one, until the caret
// goes past the last that fits.
pub(crate) fn shown_lines(total: usize, caret_line: usize, room: usize) -> Range<usize> {
    let room = room.max(1);
    let first = (caret_line + 1).saturating_sub(room);
    first..(first + room).min(total)
}

// Up and Down keep the column counted in characters and stop at a shorter line's end.
pub(crate) fn move_vertically(text: &str, caret: usize, direction: Direction) -> usize {
    let start = line_start(text, caret);
    let column = text[start..caret].chars().count();
    let target_start = match direction {
        Direction::Up if start == 0 => return caret,
        Direction::Up => line_start(text, start - 1),
        _ => match text[caret..].find('\n') {
            Some(at) => caret + at + 1,
            None => return caret,
        },
    };
    let target_end = line_end(text, target_start);
    text[target_start..target_end]
        .char_indices()
        .nth(column)
        .map_or(target_end, |(at, _)| target_start + at)
}

#[cfg(test)]
mod tests {
    use super::{line_index, line_start, move_vertically, shown_lines};
    use crate::grid::Direction;

    #[test]
    fn the_caret_reports_its_line_and_where_that_line_starts() {
        let text = "one\ntwo\nthree";
        assert_eq!((line_index(text, 2), line_start(text, 2)), (0, 0));
        assert_eq!((line_index(text, 4), line_start(text, 4)), (1, 4));
        assert_eq!((line_index(text, 13), line_start(text, 13)), (2, 8));
    }

    #[test]
    fn only_the_lines_that_fit_are_shown_and_the_caret_is_among_them() {
        assert_eq!(shown_lines(3, 0, 10), 0..3);
        assert_eq!(shown_lines(3, 2, 10), 0..3);
        assert_eq!(shown_lines(5_000, 0, 30), 0..30);
        assert_eq!(shown_lines(5_000, 29, 30), 0..30);
        assert_eq!(shown_lines(5_000, 30, 30), 1..31);
        assert_eq!(shown_lines(5_000, 4_999, 30), 4_970..5_000);
        assert_eq!(shown_lines(3, 1, 0), 1..2);
    }

    #[test]
    fn up_and_down_keep_the_column_and_stop_at_a_shorter_lines_end() {
        let text = "abcdef\nxy\nüvwxyz";
        assert_eq!(move_vertically(text, 4, Direction::Down), 9);
        assert_eq!(move_vertically(text, 9, Direction::Down), 13);
        assert_eq!(move_vertically(text, 10, Direction::Down), 10);
        assert_eq!(move_vertically(text, 12, Direction::Up), 8);
        assert_eq!(move_vertically(text, 9, Direction::Up), 2);
        assert_eq!(move_vertically(text, 3, Direction::Up), 3);
    }
}
