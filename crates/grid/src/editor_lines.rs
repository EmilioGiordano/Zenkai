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
    use super::{line_index, line_start, move_vertically};
    use crate::grid::Direction;

    #[test]
    fn the_caret_reports_its_line_and_where_that_line_starts() {
        let text = "one\ntwo\nthree";
        assert_eq!((line_index(text, 2), line_start(text, 2)), (0, 0));
        assert_eq!((line_index(text, 4), line_start(text, 4)), (1, 4));
        assert_eq!((line_index(text, 13), line_start(text, 13)), (2, 8));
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
