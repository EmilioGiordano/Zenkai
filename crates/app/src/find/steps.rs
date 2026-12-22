use zenkai_types::SheetId;

use super::{Direction, Found, SearchOrder};

// The index of the first match after `from` (or before it, going back), wrapping around.
// `matches` must be in the order `search` gives, with `sheets` the scope's tab order.
pub(super) fn next_index(
    matches: &[Found],
    sheets: &[SheetId],
    order: SearchOrder,
    from: Found,
    direction: Direction,
) -> Option<usize> {
    let last = matches.len().checked_sub(1)?;
    let key = |found: &Found| {
        (
            sheets.iter().position(|sheet| *sheet == found.sheet),
            order.key(found.pos),
        )
    };
    let from_key = key(&from);
    if from_key.0.is_none() {
        return Some(match direction {
            Direction::Next => 0,
            Direction::Previous => last,
        });
    }
    Some(match direction {
        Direction::Next => {
            let after = matches.partition_point(|found| key(found) <= from_key);
            if after > last { 0 } else { after }
        }
        Direction::Previous => {
            let before = matches.partition_point(|found| key(found) < from_key);
            before.checked_sub(1).unwrap_or(last)
        }
    })
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, SheetId};

    use super::next_index;
    use crate::find::{Direction, Found, SearchOrder};

    #[test]
    fn the_next_match_crosses_sheets_and_wraps() {
        let (one, two) = (SheetId(1), SheetId(0));
        let at = |sheet, a1: &str| Found {
            sheet,
            pos: CellPos::parse_a1(a1).unwrap(),
        };
        let matches = [at(one, "B2"), at(two, "A1"), at(two, "C9")];
        let sheets = [one, two];
        let rows = SearchOrder::ByRows;
        let next = |from, direction| next_index(&matches, &sheets, rows, from, direction);
        assert_eq!(next(at(one, "A1"), Direction::Next), Some(0));
        assert_eq!(next(at(one, "B2"), Direction::Next), Some(1));
        assert_eq!(next(at(two, "C9"), Direction::Next), Some(0));
        assert_eq!(next(at(two, "A1"), Direction::Previous), Some(0));
        assert_eq!(next(at(one, "A1"), Direction::Previous), Some(2));
        assert_eq!(next(at(SheetId(7), "A1"), Direction::Next), Some(0));
        assert_eq!(
            next_index(&[], &sheets, rows, at(one, "A1"), Direction::Next),
            None
        );
    }
}
