use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

use crate::error::EngineError;
use crate::workbook::rejected;

// IronCalc looks for a blank cell of a rule in each of its areas only up to 64 of them
// (`MAX_CHECKED_RANGES` in `vendor/ironcalc_base/src/cf_runs.rs`), so a rule made here never
// has more and Less Than formats its blanks as Excel does.
pub(crate) const MAX_AREAS: usize = 64;
// An area is 16 bytes, so reading or trimming one rule never holds more than 256 KiB of
// them, whatever a file's rule holds.
const MAX_TRIMMED_AREAS: usize = 16_384;

// `None` when one of the areas is not a reference or there are more than
// `MAX_TRIMMED_AREAS` of them, which leaves the rule unread. It stops at the first area
// past the cap, so a hostile file's range costs no more than that.
pub(crate) fn parse_sqref(sqref: &str) -> Option<Vec<Range>> {
    let mut areas = Vec::new();
    for text in sqref.split_whitespace() {
        if areas.len() == MAX_TRIMMED_AREAS {
            return None;
        }
        areas.push(parse_area(text)?);
    }
    Some(areas)
}

// `A1`, `A1:C3`, and the whole columns `A:C` and whole rows `1:3` Excel writes.
fn parse_area(text: &str) -> Option<Range> {
    if let Some(range) = Range::parse_a1(text) {
        return Some(range);
    }
    let (first, last) = text.split_once(':')?;
    let bare = |part: &str| part.replace('$', "");
    let (first, last) = (bare(first), bare(last));
    let letters = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphabetic());
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if letters(&first) && letters(&last) {
        let start = CellPos::parse_a1(&format!("{first}1"))?;
        let end = CellPos::parse_a1(&format!("{last}1"))?;
        return Some(Range::new(
            CellPos::new(RowIdx::default(), start.col),
            CellPos::new(RowIdx::LAST, end.col),
        ));
    }
    if digits(&first) && digits(&last) {
        let start = CellPos::parse_a1(&format!("A{first}"))?;
        let end = CellPos::parse_a1(&format!("A{last}"))?;
        return Some(Range::new(
            CellPos::new(start.row, ColIdx::default()),
            CellPos::new(end.row, ColIdx::LAST),
        ));
    }
    None
}

pub(crate) fn sqref(areas: &[Range]) -> String {
    areas
        .iter()
        .map(Range::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}

// The top-left cell of the box around `areas`, which IronCalc reads a rule's relative
// references from.
pub(crate) fn anchor(areas: &[Range]) -> CellPos {
    let row = areas.iter().map(|area| area.start.row).min();
    let col = areas.iter().map(|area| area.start.col).min();
    CellPos::new(row.unwrap_or_default(), col.unwrap_or_default())
}

pub(crate) fn touches(areas: &[Range], selection: &[Range]) -> bool {
    areas
        .iter()
        .any(|area| selection.iter().any(|cut| area.intersects(cut)))
}

// The cells of `area` outside `cut`: the rows above and below it, then the columns left and
// right of it beside the cut rows.
fn without(area: Range, cut: Range) -> Vec<Range> {
    let Some(overlap) = area.intersection(&cut) else {
        return vec![area];
    };
    let mut pieces = Vec::with_capacity(4);
    if overlap.start.row > area.start.row {
        let last = CellPos::new(overlap.start.row.offset(-1), area.end.col);
        pieces.push(Range::new(area.start, last));
    }
    if overlap.end.row < area.end.row {
        let first = CellPos::new(overlap.end.row.offset(1), area.start.col);
        pieces.push(Range::new(first, area.end));
    }
    if overlap.start.col > area.start.col {
        pieces.push(Range::new(
            CellPos::new(overlap.start.row, area.start.col),
            CellPos::new(overlap.end.row, overlap.start.col.offset(-1)),
        ));
    }
    if overlap.end.col < area.end.col {
        pieces.push(Range::new(
            CellPos::new(overlap.start.row, overlap.end.col.offset(1)),
            CellPos::new(overlap.end.row, area.end.col),
        ));
    }
    pieces
}

pub(crate) fn subtract(areas: &[Range], cuts: &[Range]) -> Result<Vec<Range>, EngineError> {
    let mut left = areas.to_vec();
    for cut in cuts {
        left = left
            .into_iter()
            .flat_map(|area| without(area, *cut))
            .collect();
        if left.len() > MAX_TRIMMED_AREAS {
            return Err(rejected(format!(
                "a rule would be split into more than {MAX_TRIMMED_AREAS} areas"
            )));
        }
    }
    Ok(left)
}

// The selection as areas that do not overlap, each later area without what the earlier
// ones hold: a cell in two areas would count twice for Duplicate Values.
pub(crate) fn disjoint(selection: &[Range]) -> Result<Vec<Range>, EngineError> {
    if selection.len() > MAX_AREAS {
        return Err(too_many_areas());
    }
    let mut areas: Vec<Range> = Vec::new();
    for area in selection {
        let added = subtract(&[*area], &areas)?;
        areas.extend(added);
        if areas.len() > MAX_AREAS {
            return Err(too_many_areas());
        }
    }
    if areas.is_empty() {
        return Err(rejected("select the cells the rule applies to"));
    }
    Ok(areas)
}

// Clear counts the areas left after making them disjoint, so overlapping selections that
// collapse to at most 64 areas still clear instead of refusing on their raw count.
pub(crate) fn disjoint_for_clear(selection: &[Range]) -> Result<Vec<Range>, EngineError> {
    let mut areas: Vec<Range> = Vec::new();
    for area in selection {
        let added = subtract(&[*area], &areas)?;
        areas.extend(added);
        if areas.len() > MAX_AREAS {
            return Err(too_many_areas());
        }
    }
    Ok(areas)
}

fn too_many_areas() -> EngineError {
    rejected(format!(
        "a rule applies to at most {MAX_AREAS} areas; select fewer"
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn cells(areas: &[Range]) -> Vec<CellPos> {
        let mut cells: Vec<CellPos> = areas.iter().flat_map(|area| area.positions()).collect();
        cells.sort_by_key(|pos| (pos.row, pos.col));
        cells
    }

    #[test]
    fn whole_columns_and_rows_are_read() {
        let areas = parse_sqref("A1 $B$2:C3 D:E 4:5").unwrap();
        assert_eq!(areas[0], range("A1"));
        assert_eq!(areas[1], range("B2:C3"));
        assert_eq!(areas[2], range("D1:E1048576"));
        assert_eq!(areas[3], range("A4:XFD5"));
        assert_eq!(sqref(&areas), "A1 B2:C3 D1:E1048576 A4:XFD5");
    }

    #[test]
    fn an_area_that_is_not_a_reference_leaves_the_rule_unread() {
        assert_eq!(parse_sqref("A1 Sheet2!B2"), None);
        assert_eq!(parse_sqref("A1:"), None);
        assert_eq!(parse_sqref("A:1"), None);
    }

    #[test]
    fn a_range_past_the_area_cap_is_left_unread() {
        let at_cap = "A1 ".repeat(MAX_TRIMMED_AREAS);
        assert_eq!(
            parse_sqref(&at_cap).map(|areas| areas.len()),
            Some(MAX_TRIMMED_AREAS)
        );
        let past_cap = format!("{at_cap}A1");
        assert_eq!(parse_sqref(&past_cap), None);
        let hostile = "A1 ".repeat(1_000_000);
        assert_eq!(parse_sqref(&hostile), None);
    }

    #[test]
    fn a_cut_in_the_middle_leaves_four_pieces() {
        let left = subtract(&[range("A1:E5")], &[range("B2:C3")]).unwrap();
        assert_eq!(
            left,
            vec![
                range("A1:E1"),
                range("A4:E5"),
                range("A2:A3"),
                range("D2:E3")
            ]
        );
    }

    #[test]
    fn a_whole_column_cut_from_its_first_rows() {
        let column = parse_sqref("A:A").unwrap();
        let left = subtract(&column, &[range("A1:A9")]).unwrap();
        assert_eq!(sqref(&left), "A10:A1048576");
    }

    #[test]
    fn overlapping_selections_become_disjoint_areas() {
        let areas = disjoint(&[range("A1:B2"), range("B2:C3")]).unwrap();
        assert_eq!(sqref(&areas), "A1:B2 B3:C3 C2");
    }

    #[test]
    fn a_selection_past_the_area_limit_is_refused() {
        let selection: Vec<Range> = (0..=MAX_AREAS)
            .map(|row| range(&format!("A{}", row * 2 + 1)))
            .collect();
        assert!(disjoint(&selection).is_err());
        assert!(disjoint(&selection[..MAX_AREAS]).is_ok());
        assert!(disjoint(&[]).is_err());
    }

    #[test]
    fn clearing_counts_areas_after_making_them_disjoint() {
        let repeated = vec![range("A1:A2"); MAX_AREAS + 1];
        assert!(disjoint(&repeated).is_err());
        assert_eq!(disjoint_for_clear(&repeated).unwrap(), vec![range("A1:A2")]);
    }

    fn small_range() -> impl Strategy<Value = Range> {
        (0u32..8, 0u16..8, 0u32..8, 0u16..8).prop_map(|(a, b, c, d)| {
            Range::new(
                CellPos::new(RowIdx::new(a).unwrap(), ColIdx::new(b).unwrap()),
                CellPos::new(RowIdx::new(c).unwrap(), ColIdx::new(d).unwrap()),
            )
        })
    }

    proptest! {
        #[test]
        fn subtracting_keeps_exactly_the_cells_outside_the_cuts(
            areas in prop::collection::vec(small_range(), 1..4),
            cuts in prop::collection::vec(small_range(), 1..4),
        ) {
            let areas = disjoint(&areas).unwrap();
            let left = subtract(&areas, &cuts).unwrap();
            let expected: Vec<CellPos> = cells(&areas)
                .into_iter()
                .filter(|pos| !cuts.iter().any(|cut| cut.contains(*pos)))
                .collect();
            prop_assert_eq!(cells(&left), expected);
        }

        #[test]
        fn disjoint_areas_cover_the_selection_once(
            selection in prop::collection::vec(small_range(), 1..5),
        ) {
            let areas = disjoint(&selection).unwrap();
            let mut expected: Vec<CellPos> = selection.iter().flat_map(|area| area.positions()).collect();
            expected.sort_by_key(|pos| (pos.row, pos.col));
            expected.dedup();
            prop_assert_eq!(cells(&areas), expected);
        }
    }
}
