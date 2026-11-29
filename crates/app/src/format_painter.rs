use zenkai_engine::tiled_range;
use zenkai_types::{Range, SheetId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub sheet: SheetId,
    pub range: Range,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormatPainter {
    #[default]
    Off,
    Armed(Source),
    Locked(Source),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Click(u8),
    Lock,
    Paint(Range),
    PaintSucceeded,
    Esc { notice_showing: bool },
    UndoRedo,
    StructuralEdit,
    OtherEdit,
    EditStarted,
    CopyOrCut,
    WorkbookClosedOrSwitched,
    SourceSheetDeleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Armed { clear_clipboard: bool },
    Disarmed,
    Paint { source: Source, painted: Range },
    PastSheetEdge,
    DismissNotice,
    PropagateEsc,
}

impl FormatPainter {
    pub fn is_active(self) -> bool {
        !matches!(self, FormatPainter::Off)
    }

    pub fn source(self) -> Option<Source> {
        match self {
            FormatPainter::Off => None,
            FormatPainter::Armed(source) | FormatPainter::Locked(source) => Some(source),
        }
    }

    pub fn marquee_for(self, active_sheet: SheetId) -> Option<Range> {
        self.source()
            .filter(|source| source.sheet == active_sheet)
            .map(|source| source.range)
    }

    pub fn step(&mut self, input: Input, selection: Source) -> Effect {
        match (*self, input) {
            (FormatPainter::Off, Input::Click(1)) => {
                *self = FormatPainter::Armed(selection);
                Effect::Armed {
                    clear_clipboard: true,
                }
            }
            (FormatPainter::Armed(_) | FormatPainter::Locked(_), Input::Click(1)) => {
                *self = FormatPainter::Off;
                Effect::Disarmed
            }
            (_, Input::Click(count)) if count >= 2 => {
                *self = FormatPainter::Locked(selection);
                Effect::Armed {
                    clear_clipboard: true,
                }
            }
            (_, Input::Click(_)) => Effect::None,
            (FormatPainter::Off, Input::Lock) => {
                *self = FormatPainter::Locked(selection);
                Effect::Armed {
                    clear_clipboard: true,
                }
            }
            (FormatPainter::Armed(source), Input::Lock) => {
                *self = FormatPainter::Locked(source);
                Effect::Armed {
                    clear_clipboard: true,
                }
            }
            (FormatPainter::Locked(_), Input::Lock) => {
                *self = FormatPainter::Off;
                Effect::Disarmed
            }
            (
                FormatPainter::Armed(source) | FormatPainter::Locked(source),
                Input::Paint(target),
            ) => match tiled_range(source.range, target) {
                Some(painted) => Effect::Paint { source, painted },
                None => Effect::PastSheetEdge,
            },
            (FormatPainter::Off, Input::Paint(_)) => Effect::None,
            (FormatPainter::Armed(_), Input::PaintSucceeded) => {
                *self = FormatPainter::Off;
                Effect::Disarmed
            }
            (FormatPainter::Locked(_) | FormatPainter::Off, Input::PaintSucceeded) => Effect::None,
            (FormatPainter::Armed(_) | FormatPainter::Locked(_), Input::Esc { .. }) => {
                *self = FormatPainter::Off;
                Effect::Disarmed
            }
            (
                FormatPainter::Off,
                Input::Esc {
                    notice_showing: true,
                },
            ) => Effect::DismissNotice,
            (
                FormatPainter::Off,
                Input::Esc {
                    notice_showing: false,
                },
            ) => Effect::PropagateEsc,
            (_, Input::UndoRedo) => Effect::None,
            (
                FormatPainter::Armed(_) | FormatPainter::Locked(_),
                Input::StructuralEdit
                | Input::SourceSheetDeleted
                | Input::OtherEdit
                | Input::EditStarted
                | Input::CopyOrCut
                | Input::WorkbookClosedOrSwitched,
            ) => {
                *self = FormatPainter::Off;
                Effect::Disarmed
            }
            (
                FormatPainter::Off,
                Input::StructuralEdit
                | Input::SourceSheetDeleted
                | Input::OtherEdit
                | Input::EditStarted
                | Input::CopyOrCut
                | Input::WorkbookClosedOrSwitched,
            ) => Effect::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use zenkai_engine::{tiled_extent, tiled_range};
    use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

    use super::{Effect, FormatPainter, Input, Source};

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn source(a1: &str) -> Source {
        Source {
            sheet: SheetId(0),
            range: range(a1),
        }
    }

    fn tile_in_memory<T: Clone>(
        grid: &mut [Vec<T>],
        source: Range,
        target: Range,
    ) -> Option<Range> {
        let painted = tiled_range(source, target)?;
        let sh = source.rows() as usize;
        let sw = usize::from(source.cols());
        let sr0 = source.start.row.get() as usize;
        let sc0 = usize::from(source.start.col.get());
        let snapshot: Vec<Vec<T>> = (0..sh)
            .map(|dr| (0..sw).map(|dc| grid[sr0 + dr][sc0 + dc].clone()).collect())
            .collect();
        let tr0 = painted.start.row.get() as usize;
        let tc0 = usize::from(painted.start.col.get());
        for dr in 0..painted.rows() as usize {
            for dc in 0..usize::from(painted.cols()) {
                grid[tr0 + dr][tc0 + dc] = snapshot[dr % sh][dc % sw].clone();
            }
        }
        Some(painted)
    }

    #[test]
    fn state_table_click_and_lock_transitions() {
        let s1 = source("A1:B2");
        let s2 = source("D4:E5");
        let mut p = FormatPainter::Off;

        assert_eq!(
            p.step(Input::Click(1), s1),
            Effect::Armed {
                clear_clipboard: true
            }
        );
        assert_eq!(p, FormatPainter::Armed(s1));
        assert_eq!(p.marquee_for(SheetId(0)), Some(s1.range));
        assert_eq!(p.marquee_for(SheetId(1)), None);

        assert_eq!(p.step(Input::Click(1), s2), Effect::Disarmed);
        assert_eq!(p, FormatPainter::Off);

        assert_eq!(
            p.step(Input::Lock, s1),
            Effect::Armed {
                clear_clipboard: true
            }
        );
        assert_eq!(p, FormatPainter::Locked(s1));

        assert_eq!(p.step(Input::Lock, s2), Effect::Disarmed);
        assert_eq!(p, FormatPainter::Off);

        p.step(Input::Click(1), s1);
        assert_eq!(
            p.step(Input::Lock, s2),
            Effect::Armed {
                clear_clipboard: true
            }
        );
        assert_eq!(p, FormatPainter::Locked(s1));
    }

    #[test]
    fn state_table_four_click_sequences() {
        let s1 = source("A1:B2");
        let s2 = source("C3:D4");

        let mut p = FormatPainter::Off;
        p.step(Input::Click(1), s1);
        assert_eq!(p, FormatPainter::Armed(s1));
        p.step(Input::Click(2), s1);
        assert_eq!(p, FormatPainter::Locked(s1));

        p.step(Input::Click(1), s1);
        assert_eq!(p, FormatPainter::Off);
        p.step(Input::Click(2), s1);
        assert_eq!(p, FormatPainter::Locked(s1));
        p.step(Input::Click(1), s1);
        assert_eq!(p, FormatPainter::Off);

        p.step(Input::Click(1), s1);
        assert_eq!(p, FormatPainter::Armed(s1));
        p.step(Input::Click(1), s1);
        assert_eq!(p, FormatPainter::Off);
        p.step(Input::Click(2), s1);
        assert_eq!(p, FormatPainter::Locked(s1));

        let mut p = FormatPainter::Armed(s1);
        p.step(Input::Click(1), s2);
        assert_eq!(p, FormatPainter::Off);
        p.step(Input::Click(2), s2);
        assert_eq!(p, FormatPainter::Locked(s2));
    }

    #[test]
    fn state_table_paint_armed_locked_off_and_refused() {
        let s = source("A1:B2");
        let t1 = range("D4:G7");
        let t2 = range("H1:I2");

        let mut off = FormatPainter::Off;
        assert_eq!(off.step(Input::Paint(t1), s), Effect::None);
        assert_eq!(off, FormatPainter::Off);
        assert_eq!(off.step(Input::PaintSucceeded, s), Effect::None);
        assert_eq!(off, FormatPainter::Off);

        let mut armed = FormatPainter::Armed(s);
        assert_eq!(
            armed.step(Input::Paint(t1), s),
            Effect::Paint {
                source: s,
                painted: t1
            }
        );
        assert_eq!(armed, FormatPainter::Armed(s));
        assert_eq!(armed.step(Input::PaintSucceeded, s), Effect::Disarmed);
        assert_eq!(armed, FormatPainter::Off);

        // When the engine refuses (e.g. size limit or unsupported pattern), PaintSucceeded is
        // never dispatched and the painter keeps its prior state.
        let mut armed_refused = FormatPainter::Armed(s);
        assert_eq!(
            armed_refused.step(Input::Paint(t1), s),
            Effect::Paint {
                source: s,
                painted: t1
            }
        );
        assert_eq!(armed_refused, FormatPainter::Armed(s));

        let mut locked = FormatPainter::Locked(s);
        assert_eq!(
            locked.step(Input::Paint(t1), s),
            Effect::Paint {
                source: s,
                painted: t1
            }
        );
        assert_eq!(locked, FormatPainter::Locked(s));
        assert_eq!(locked.step(Input::PaintSucceeded, s), Effect::None);
        assert_eq!(locked, FormatPainter::Locked(s));
        assert_eq!(
            locked.step(Input::Paint(t2), s),
            Effect::Paint {
                source: s,
                painted: t2
            }
        );
        assert_eq!(locked.step(Input::PaintSucceeded, s), Effect::None);
        assert_eq!(locked, FormatPainter::Locked(s));

        let col_b = source("B1:B1048576");
        let mut armed_col = FormatPainter::Armed(col_b);
        assert_eq!(
            armed_col.step(Input::Paint(range("D5")), col_b),
            Effect::PastSheetEdge
        );
        assert_eq!(armed_col, FormatPainter::Armed(col_b));

        let mut locked_col = FormatPainter::Locked(col_b);
        assert_eq!(
            locked_col.step(Input::Paint(range("D5")), col_b),
            Effect::PastSheetEdge
        );
        assert_eq!(locked_col, FormatPainter::Locked(col_b));
    }

    #[test]
    fn state_table_esc_with_and_without_notice() {
        let s = source("A1");

        let mut armed = FormatPainter::Armed(s);
        assert_eq!(
            armed.step(
                Input::Esc {
                    notice_showing: false
                },
                s
            ),
            Effect::Disarmed
        );
        assert_eq!(armed, FormatPainter::Off);

        let mut armed = FormatPainter::Armed(s);
        assert_eq!(
            armed.step(
                Input::Esc {
                    notice_showing: true
                },
                s
            ),
            Effect::Disarmed
        );
        assert_eq!(armed, FormatPainter::Off);

        let mut locked = FormatPainter::Locked(s);
        assert_eq!(
            locked.step(
                Input::Esc {
                    notice_showing: true
                },
                s
            ),
            Effect::Disarmed
        );
        assert_eq!(locked, FormatPainter::Off);

        let mut off = FormatPainter::Off;
        assert_eq!(
            off.step(
                Input::Esc {
                    notice_showing: true
                },
                s
            ),
            Effect::DismissNotice
        );
        assert_eq!(
            off.step(
                Input::Esc {
                    notice_showing: false
                },
                s
            ),
            Effect::PropagateEsc
        );
        assert_eq!(off, FormatPainter::Off);
    }

    #[test]
    fn state_table_undo_redo_and_disarming_inputs() {
        let s = source("A1:B2");

        for start in [FormatPainter::Armed(s), FormatPainter::Locked(s)] {
            let mut p = start;
            assert_eq!(p.step(Input::UndoRedo, s), Effect::None);
            assert_eq!(p, start);

            for input in [
                Input::StructuralEdit,
                Input::SourceSheetDeleted,
                Input::OtherEdit,
                Input::EditStarted,
                Input::CopyOrCut,
                Input::WorkbookClosedOrSwitched,
            ] {
                let mut q = start;
                assert_eq!(q.step(input, s), Effect::Disarmed, "{input:?}");
                assert_eq!(q, FormatPainter::Off, "{input:?}");
            }
        }
    }

    #[test]
    fn tiling_nine_spec_cases() {
        assert_eq!(tiled_extent(4, 2), 4);
        assert_eq!(tiled_extent(3, 2), 2);
        assert_eq!(tiled_extent(1, 2), 2);
        assert_eq!(tiled_extent(2, 3), 3);

        assert_eq!(
            tiled_range(range("A1:B2"), range("D4:G7")),
            Some(range("D4:G7"))
        );
        assert_eq!(
            tiled_range(range("A1"), range("D4:G6")),
            Some(range("D4:G6"))
        );
        assert_eq!(
            tiled_range(range("A1:B2"), range("D4")),
            Some(range("D4:E5"))
        );
        assert_eq!(
            tiled_range(range("A1:C3"), range("D4:E5")),
            Some(range("D4:F6"))
        );
        assert_eq!(
            tiled_range(range("A1:B2"), range("D4:F6")),
            Some(range("D4:E5"))
        );
        assert_eq!(
            tiled_range(range("A1:B2"), range("D4:F7")),
            Some(range("D4:E7"))
        );
        assert_eq!(
            tiled_range(range("B1:B1048576"), range("D1:G1048576")),
            Some(range("D1:G1048576"))
        );
        assert_eq!(tiled_range(range("B1:B1048576"), range("D5")), None);
        assert_eq!(
            tiled_range(range("A2:XFD2"), range("A4:XFD6")),
            Some(range("A4:XFD6"))
        );
    }

    proptest! {
        #[test]
        fn tiling_property_and_overlap_equals_copy(
            sr in 0u32..4,
            sc in 0u16..4,
            sh in 1u32..=4,
            sw in 1u16..=4,
            tr in 0u32..6,
            tc in 0u16..6,
            th in 1u32..=6,
            tw in 1u16..=6,
        ) {
            let source = Range::new(
                CellPos::new(RowIdx::clamped(i64::from(sr)), ColIdx::clamped(i64::from(sc))),
                CellPos::new(
                    RowIdx::clamped(i64::from(sr + sh - 1)),
                    ColIdx::clamped(i64::from(sc + sw - 1)),
                ),
            );
            let target = Range::new(
                CellPos::new(RowIdx::clamped(i64::from(tr)), ColIdx::clamped(i64::from(tc))),
                CellPos::new(
                    RowIdx::clamped(i64::from(tr + th - 1)),
                    ColIdx::clamped(i64::from(tc + tw - 1)),
                ),
            );
            let mut grid: Vec<Vec<u32>> = (0..16)
                .map(|r| (0..16).map(|c| r * 100 + c).collect())
                .collect();
            let before = grid.clone();
            let painted = tile_in_memory(&mut grid, source, target).unwrap();
            prop_assert_eq!(painted.start, target.start);
            prop_assert!(painted.rows() >= source.rows());
            prop_assert!(painted.cols() >= source.cols());

            for r in 0..16u32 {
                for c in 0..16u16 {
                    let pos = CellPos::new(RowIdx::clamped(i64::from(r)), ColIdx::clamped(i64::from(c)));
                    if painted.contains(pos) {
                        let dr = (r - painted.start.row.get()) % source.rows();
                        let dc = (c - painted.start.col.get()) % source.cols();
                        let expected = before[(sr + dr) as usize][usize::from(sc + dc)];
                        prop_assert_eq!(grid[r as usize][usize::from(c)], expected);
                    } else {
                        prop_assert_eq!(
                            grid[r as usize][usize::from(c)],
                            before[r as usize][usize::from(c)]
                        );
                    }
                }
            }
        }
    }
}
