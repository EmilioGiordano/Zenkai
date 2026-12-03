use zenkai_types::{CellPos, Range};

#[derive(Debug, PartialEq, Eq)]
pub enum FilterTarget {
    Range(Range),
    CurrentRegion,
    Nothing,
}

// Ctrl+Shift+L filters the selection when it holds more than one cell, else the current
// region of the active cell; the first row is the header. A selection that runs past the
// used area (whole columns) is cut to it; a lone empty cell with nothing around it has
// nothing to filter, as in Excel. The region itself is read later, on the worker, because
// on a table of a million rows it takes long enough to be noticed.
pub fn filter_target(
    selection: Range,
    used_end: CellPos,
    filled_around_active: bool,
) -> FilterTarget {
    if selection.cell_count() > 1
        && let Some(range) = selection.clip_to(used_end)
    {
        return FilterTarget::Range(range);
    }
    if filled_around_active {
        FilterTarget::CurrentRegion
    } else {
        FilterTarget::Nothing
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range};

    use super::{FilterTarget, filter_target};

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn end(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    #[test]
    fn one_cell_filters_its_current_region() {
        assert_eq!(
            filter_target(range("B3"), end("D9"), true),
            FilterTarget::CurrentRegion
        );
    }

    #[test]
    fn a_selection_of_several_cells_filters_exactly_that() {
        assert_eq!(
            filter_target(range("B2:C5"), end("D9"), true),
            FilterTarget::Range(range("B2:C5"))
        );
    }

    #[test]
    fn whole_columns_are_cut_to_the_used_area() {
        assert_eq!(
            filter_target(range("B1:C1048576"), end("D9"), true),
            FilterTarget::Range(range("B1:C9"))
        );
    }

    #[test]
    fn a_lone_empty_cell_with_nothing_around_it_has_nothing_to_filter() {
        assert_eq!(
            filter_target(range("F20"), end("D9"), false),
            FilterTarget::Nothing
        );
    }

    #[test]
    fn a_selection_wholly_past_the_used_area_falls_back_to_the_region() {
        assert_eq!(
            filter_target(range("F20:G30"), end("D9"), true),
            FilterTarget::CurrentRegion
        );
        assert_eq!(
            filter_target(range("F20:G30"), end("D9"), false),
            FilterTarget::Nothing
        );
    }
}
