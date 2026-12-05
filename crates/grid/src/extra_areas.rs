use zenkai_types::{ColIdx, Range, RowIdx};

// The extra selected areas that reach the viewport, found in one pass per frame, and which
// of the visible columns and rows they cover, so the headers never rescan the areas.
#[derive(Default)]
pub(crate) struct VisibleExtras {
    pub(crate) areas: Vec<Range>,
    columns: Vec<bool>,
    rows: Vec<bool>,
}

impl VisibleExtras {
    // `columns` and `rows` are the visible ones in ascending order.
    pub(crate) fn find(extras: &[Range], columns: &[ColIdx], rows: &[RowIdx]) -> VisibleExtras {
        let (Some(first_col), Some(last_col), Some(first_row), Some(last_row)) =
            (columns.first(), columns.last(), rows.first(), rows.last())
        else {
            return VisibleExtras::default();
        };
        let areas: Vec<Range> = extras
            .iter()
            .filter(|extra| {
                extra.end.col >= *first_col
                    && extra.start.col <= *last_col
                    && extra.end.row >= *first_row
                    && extra.start.row <= *last_row
            })
            .copied()
            .collect();
        let column_spans: Vec<(ColIdx, ColIdx)> = areas
            .iter()
            .map(|area| (area.start.col, area.end.col))
            .collect();
        let row_spans: Vec<(RowIdx, RowIdx)> = areas
            .iter()
            .map(|area| (area.start.row, area.end.row))
            .collect();
        VisibleExtras {
            columns: covered(columns, &column_spans),
            rows: covered(rows, &row_spans),
            areas,
        }
    }

    // `index` counts into the visible columns given to `find`.
    pub(crate) fn covers_column(&self, index: usize) -> bool {
        self.columns.get(index).copied().unwrap_or(false)
    }

    pub(crate) fn covers_row(&self, index: usize) -> bool {
        self.rows.get(index).copied().unwrap_or(false)
    }
}

// Which of the ascending `visible` keys fall inside any of the spans.
fn covered<T: Ord + Copy>(visible: &[T], spans: &[(T, T)]) -> Vec<bool> {
    let mut starts = vec![0i64; visible.len() + 1];
    for &(first, last) in spans {
        let from = visible.partition_point(|key| *key < first);
        let to = visible.partition_point(|key| *key <= last);
        if from < to {
            starts[from] += 1;
            starts[to] -= 1;
        }
    }
    let mut open = 0;
    starts[..visible.len()]
        .iter()
        .map(|change| {
            open += change;
            open > 0
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use zenkai_types::{ColIdx, Range, RowIdx};

    use super::VisibleExtras;

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn columns(from: i64, to: i64) -> Vec<ColIdx> {
        (from..=to).map(ColIdx::clamped).collect()
    }

    fn rows(from: i64, to: i64) -> Vec<RowIdx> {
        (from..=to).map(RowIdx::clamped).collect()
    }

    #[test]
    fn only_areas_that_reach_the_viewport_are_kept() {
        let extras = [range("B2:C3"), range("A500:A600"), range("Z1:Z2")];
        let found = VisibleExtras::find(&extras, &columns(0, 9), &rows(0, 19));
        assert_eq!(found.areas, vec![range("B2:C3")]);
    }

    #[test]
    fn headers_are_marked_by_visible_position() {
        let extras = [range("B2:C3"), range("E10:E400")];
        let found = VisibleExtras::find(&extras, &columns(0, 5), &rows(0, 11));
        let marked_columns: Vec<usize> = (0..6).filter(|i| found.covers_column(*i)).collect();
        let marked_rows: Vec<usize> = (0..12).filter(|i| found.covers_row(*i)).collect();
        assert_eq!(marked_columns, vec![1, 2, 4]);
        assert_eq!(marked_rows, vec![1, 2, 9, 10, 11]);
    }

    #[test]
    fn overlapping_areas_mark_a_header_once_and_gaps_stay_unmarked() {
        let extras = [range("A1:C1"), range("B1:D1")];
        let visible_columns = vec![ColIdx::clamped(0), ColIdx::clamped(1), ColIdx::clamped(5)];
        let found = VisibleExtras::find(&extras, &visible_columns, &rows(0, 0));
        assert!(found.covers_column(0));
        assert!(found.covers_column(1));
        assert!(!found.covers_column(2));
    }

    #[test]
    fn nothing_visible_finds_nothing() {
        let found = VisibleExtras::find(&[range("A1:B2")], &[], &[]);
        assert!(found.areas.is_empty());
        assert!(!found.covers_column(0));
    }
}
