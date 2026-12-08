use std::sync::Arc;

use gpui_kit::Modifiers;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

use crate::grid::Selection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Row(RowIdx),
    Column(ColIdx),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    Replace,
    ExtendActive,
    AddArea,
}

impl Press {
    pub(crate) fn of(modifiers: &Modifiers) -> Press {
        if modifiers.shift {
            Press::ExtendActive
        } else if modifiers.secondary() {
            Press::AddArea
        } else {
            Press::Replace
        }
    }
}

// The selection as the header gestures see it: the area holding the active cell, then the
// areas added before it. Each gesture returns the whole next state, so no step can leave an
// area empty or the active cell outside the area that holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Areas {
    pub(crate) selection: Selection,
    pub(crate) extras: Arc<[Range]>,
}

impl Areas {
    // The areas after a press on a header, and the line a drag from it keeps as its anchor.
    // Shift extends the active area from the active cell's line and drops the other areas;
    // Ctrl adds the line as a new area and keeps the rest.
    pub(crate) fn pressed(&self, line: Line, press: Press) -> (Areas, Line) {
        let extend = press == Press::ExtendActive;
        let (selection, anchor) = match line {
            Line::Row(row) => {
                let from = if extend {
                    self.selection.active.row
                } else {
                    row
                };
                (rows_between(from, row), Line::Row(from))
            }
            Line::Column(col) => {
                let from = if extend {
                    self.selection.active.col
                } else {
                    col
                };
                (columns_between(from, col), Line::Column(from))
            }
        };
        let extras = match press {
            Press::AddArea => std::iter::once(self.selection.range())
                .chain(self.extras.iter().copied())
                .collect(),
            Press::Replace | Press::ExtendActive => Arc::default(),
        };
        (Areas { selection, extras }, anchor)
    }

    // The areas while the pointer drags from `anchor` to `to`; the areas kept under the
    // dragged one stay as they were. A line on the other axis changes nothing.
    pub(crate) fn dragged(&self, anchor: Line, to: Line) -> Areas {
        let selection = match (anchor, to) {
            (Line::Row(from), Line::Row(to)) => rows_between(from, to),
            (Line::Column(from), Line::Column(to)) => columns_between(from, to),
            (Line::Row(_), Line::Column(_)) | (Line::Column(_), Line::Row(_)) => self.selection,
        };
        Areas {
            selection,
            extras: Arc::clone(&self.extras),
        }
    }

    // Ctrl+Space: every area becomes the whole columns it touches; the active cell moves to
    // the first row.
    pub(crate) fn whole_columns(&self) -> Areas {
        let columns_of = |area: &Range| {
            Range::new(
                CellPos::new(RowIdx::default(), area.start.col),
                CellPos::new(RowIdx::LAST, area.end.col),
            )
        };
        Areas {
            selection: Selection {
                active: CellPos::new(RowIdx::default(), self.selection.active.col),
                corner: CellPos::new(RowIdx::LAST, self.selection.corner.col),
            },
            extras: self.extras.iter().map(columns_of).collect(),
        }
    }

    // Shift+Space: the same for rows.
    pub(crate) fn whole_rows(&self) -> Areas {
        let rows_of = |area: &Range| {
            Range::new(
                CellPos::new(area.start.row, ColIdx::default()),
                CellPos::new(area.end.row, ColIdx::LAST),
            )
        };
        Areas {
            selection: Selection {
                active: CellPos::new(self.selection.active.row, ColIdx::default()),
                corner: CellPos::new(self.selection.corner.row, ColIdx::LAST),
            },
            extras: self.extras.iter().map(rows_of).collect(),
        }
    }
}

fn rows_between(from: RowIdx, to: RowIdx) -> Selection {
    Selection {
        active: CellPos::new(from, ColIdx::default()),
        corner: CellPos::new(to, ColIdx::LAST),
    }
}

fn columns_between(from: ColIdx, to: ColIdx) -> Selection {
    Selection {
        active: CellPos::new(RowIdx::default(), from),
        corner: CellPos::new(RowIdx::LAST, to),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn row(index: u32) -> Line {
        Line::Row(RowIdx::clamped(i64::from(index)))
    }

    fn column(index: u16) -> Line {
        Line::Column(ColIdx::clamped(i64::from(index)))
    }

    fn areas_of(areas: &Areas) -> Vec<Range> {
        std::iter::once(areas.selection.range())
            .chain(areas.extras.iter().copied())
            .collect()
    }

    fn columns(first: u16, last: u16) -> Range {
        Range::new(
            CellPos::new(RowIdx::default(), ColIdx::clamped(i64::from(first))),
            CellPos::new(RowIdx::LAST, ColIdx::clamped(i64::from(last))),
        )
    }

    fn rows(first: u32, last: u32) -> Range {
        Range::new(
            CellPos::new(RowIdx::clamped(i64::from(first)), ColIdx::default()),
            CellPos::new(RowIdx::clamped(i64::from(last)), ColIdx::LAST),
        )
    }

    #[test]
    fn a_drag_across_headers_is_one_area_with_the_active_cell_on_the_first_line() {
        let start = Areas::default();
        let (pressed, anchor) = start.pressed(column(1), Press::Replace);
        let dragged = pressed.dragged(anchor, column(4));
        assert_eq!(areas_of(&dragged), vec![columns(1, 4)]);
        assert_eq!(
            dragged.selection.active,
            CellPos::new(RowIdx::default(), ColIdx::clamped(1))
        );
        let backwards = pressed.dragged(anchor, column(0));
        assert_eq!(areas_of(&backwards), vec![columns(0, 1)]);
        assert_eq!(backwards.selection.active.col, ColIdx::clamped(1));
    }

    #[test]
    fn ctrl_click_adds_an_area_and_the_one_added_last_holds_the_active_cell() {
        let (first, anchor) = Areas::default().pressed(column(1), Press::Replace);
        let first = first.dragged(anchor, column(2));
        let (second, _) = first.pressed(column(5), Press::AddArea);
        assert_eq!(areas_of(&second), vec![columns(5, 5), columns(1, 2)]);
        assert_eq!(
            second.selection.active,
            CellPos::new(RowIdx::default(), ColIdx::clamped(5))
        );
    }

    #[test]
    fn ctrl_click_inside_an_area_adds_it_again_without_merging() {
        let (first, anchor) = Areas::default().pressed(column(1), Press::Replace);
        let first = first.dragged(anchor, column(3));
        let (second, _) = first.pressed(column(2), Press::AddArea);
        assert_eq!(areas_of(&second), vec![columns(2, 2), columns(1, 3)]);
    }

    #[test]
    fn ctrl_drag_moves_only_the_area_being_added() {
        let (first, _) = Areas::default().pressed(column(1), Press::Replace);
        let (second, anchor) = first.pressed(column(4), Press::AddArea);
        let dragged = second.dragged(anchor, column(6));
        assert_eq!(areas_of(&dragged), vec![columns(4, 6), columns(1, 1)]);
    }

    #[test]
    fn shift_click_drops_the_other_areas_and_extends_from_the_active_line() {
        let (first, _) = Areas::default().pressed(column(1), Press::Replace);
        let (second, _) = first.pressed(column(5), Press::AddArea);
        let (extended, anchor) = second.pressed(column(8), Press::ExtendActive);
        assert_eq!(areas_of(&extended), vec![columns(5, 8)]);
        let shrunk = extended.dragged(anchor, column(3));
        assert_eq!(areas_of(&shrunk), vec![columns(3, 5)]);
    }

    #[test]
    fn shift_click_on_a_header_extends_from_the_active_cell_of_a_cell_selection() {
        let cells = Areas {
            selection: Selection {
                active: CellPos::parse_a1("C3").unwrap(),
                corner: CellPos::parse_a1("D4").unwrap(),
            },
            extras: Arc::default(),
        };
        let (extended, _) = cells.pressed(column(5), Press::ExtendActive);
        assert_eq!(areas_of(&extended), vec![columns(2, 5)]);
        let (by_rows, _) = cells.pressed(row(7), Press::ExtendActive);
        assert_eq!(areas_of(&by_rows), vec![rows(2, 7)]);
    }

    #[test]
    fn a_drag_over_the_other_axis_changes_nothing() {
        let (pressed, anchor) = Areas::default().pressed(column(1), Press::Replace);
        assert_eq!(pressed.dragged(anchor, row(3)), pressed);
    }

    #[test]
    fn a_column_and_a_row_can_be_selected_together() {
        let (first, _) = Areas::default().pressed(column(1), Press::Replace);
        let (second, _) = first.pressed(row(2), Press::AddArea);
        assert_eq!(areas_of(&second), vec![rows(2, 2), columns(1, 1)]);
    }

    #[test]
    fn ctrl_space_turns_every_area_into_whole_columns() {
        let cells = Areas {
            selection: Selection {
                active: CellPos::parse_a1("C3").unwrap(),
                corner: CellPos::parse_a1("D4").unwrap(),
            },
            extras: Arc::from([Range::parse_a1("F9:G10").unwrap()]),
        };
        let whole = cells.whole_columns();
        assert_eq!(areas_of(&whole), vec![columns(2, 3), columns(5, 6)]);
        assert_eq!(
            whole.selection.active,
            CellPos::new(RowIdx::default(), ColIdx::clamped(2))
        );
    }

    #[test]
    fn shift_space_turns_every_area_into_whole_rows() {
        let cells = Areas {
            selection: Selection {
                active: CellPos::parse_a1("C3").unwrap(),
                corner: CellPos::parse_a1("D4").unwrap(),
            },
            extras: Arc::from([Range::parse_a1("F9:G10").unwrap()]),
        };
        let whole = cells.whole_rows();
        assert_eq!(areas_of(&whole), vec![rows(2, 3), rows(8, 9)]);
        assert_eq!(
            whole.selection.active,
            CellPos::new(RowIdx::clamped(2), ColIdx::default())
        );
    }

    #[derive(Clone, Debug)]
    enum Gesture {
        Press(Line, Press),
        Drag(Line),
        WholeColumns,
        WholeRows,
    }

    fn any_line() -> impl Strategy<Value = Line> {
        prop_oneof![
            (0..2_000u32).prop_map(row),
            (0..60u16).prop_map(column),
            Just(row(RowIdx::LAST.get())),
            Just(column(ColIdx::LAST.get())),
        ]
    }

    fn any_press() -> impl Strategy<Value = Press> {
        prop_oneof![
            Just(Press::Replace),
            Just(Press::ExtendActive),
            Just(Press::AddArea),
        ]
    }

    fn any_gesture() -> impl Strategy<Value = Gesture> {
        prop_oneof![
            (any_line(), any_press()).prop_map(|(line, press)| Gesture::Press(line, press)),
            any_line().prop_map(Gesture::Drag),
            Just(Gesture::WholeColumns),
            Just(Gesture::WholeRows),
        ]
    }

    fn is_whole_line(area: &Range) -> bool {
        area.rows() == zenkai_types::MAX_ROWS || area.cols() == zenkai_types::MAX_COLS
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

        #[test]
        fn any_sequence_of_header_gestures_leaves_a_valid_selection(
            gestures in proptest::collection::vec(any_gesture(), 1..40)
        ) {
            let (mut areas, _) = Areas::default().pressed(column(0), Press::Replace);
            let mut anchor: Option<Line> = None;
            for gesture in gestures {
                let before = areas.clone();
                match gesture {
                    Gesture::Press(line, press) => {
                        let (next, kept) = areas.pressed(line, press);
                        if press == Press::AddArea {
                            prop_assert_eq!(next.extras.len(), before.extras.len() + 1);
                            prop_assert_eq!(next.extras[0], before.selection.range());
                        } else {
                            prop_assert!(next.extras.is_empty());
                        }
                        areas = next;
                        anchor = Some(kept);
                    }
                    Gesture::Drag(line) => {
                        if let Some(kept) = anchor {
                            areas = areas.dragged(kept, line);
                            prop_assert_eq!(areas.extras.len(), before.extras.len());
                        }
                    }
                    Gesture::WholeColumns => {
                        areas = areas.whole_columns();
                        anchor = None;
                        prop_assert_eq!(areas.extras.len(), before.extras.len());
                    }
                    Gesture::WholeRows => {
                        areas = areas.whole_rows();
                        anchor = None;
                        prop_assert_eq!(areas.extras.len(), before.extras.len());
                    }
                }
                let all = areas_of(&areas);
                prop_assert!(areas.selection.range().contains(areas.selection.active));
                prop_assert!(all.iter().all(|area| area.start.row <= area.end.row && area.start.col <= area.end.col));
                prop_assert!(all.iter().all(is_whole_line));
            }
        }
    }
}
