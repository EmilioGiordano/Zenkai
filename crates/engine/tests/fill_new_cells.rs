// Issue 835: a fill creates no cell only to hold a style while its contents are entered. Cells
// that exist empty still get the style first, so filling them shows what new cells must get.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, FillMode, Workbook};
use zenkai_types::{CellPos, CellView, ColIdx, Range, RowIdx, SheetId, ShownValues, StyleChange};

const SHEET: SheetId = SheetId(0);
// The source starts at this row and column, with room for a fill on the four sides.
const SOURCE: i64 = 5;
const MOST_FILLED: i64 = 4;
const SIDE: i64 = SOURCE + 3 + MOST_FILLED;
const FILTERED: i64 = SIDE + 2;

type Content = (&'static str, Option<&'static str>, bool);

#[derive(Clone, Copy, Debug)]
enum Line {
    Row(i64),
    Column(i64),
}

#[derive(Clone, Debug)]
struct Fill {
    lines: Vec<(Line, Option<&'static str>, bool)>,
    source: Vec<Content>,
    is_wide: bool,
    targets: Vec<((i64, i64), Content)>,
    filtered_out: Vec<bool>,
    hidden: Vec<i64>,
    towards: usize,
    filled: i64,
    mode: FillMode,
}

fn pos(row: i64, column: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(column))
}

fn code() -> impl Strategy<Value = Option<&'static str>> {
    prop::sample::select(vec![
        None,
        Some("0.00%"),
        Some("$#,##0.00"),
        Some("@"),
        Some("m/d/yyyy"),
        Some("0.00E+00"),
    ])
}

fn content() -> impl Strategy<Value = Content> {
    let text = prop::sample::select(vec![
        "",
        "10%",
        "$10",
        "5",
        "2.5",
        "0.000001",
        "'007",
        "'10%",
        "'=1+1",
        "Item 1",
        "x",
        // The next of the series reads as a date.
        "1/0",
        "Jan 0",
        "3/15/2024",
        "10:30",
        "TRUE",
        "#N/A",
        "=$Z$1+1",
        "=$Z$2",
        "=A1048576",
    ]);
    (text, code(), any::<bool>())
}

fn fill() -> impl Strategy<Value = Fill> {
    let line = (any::<bool>(), 0..SIDE).prop_map(|(is_row, index)| {
        if is_row {
            Line::Row(index)
        } else {
            Line::Column(index)
        }
    });
    let mode = prop::sample::select(vec![FillMode::Auto, FillMode::Copy, FillMode::Series]);
    (
        prop::collection::vec((line, code(), any::<bool>()), 0..4),
        prop::collection::vec(content(), 1..4),
        any::<bool>(),
        prop::collection::vec(((0..SIDE, 0..SIDE), content()), 0..8),
        prop::collection::vec(prop::bool::weighted(0.2), SIDE as usize),
        prop::collection::vec(0..SIDE, 0..3),
        0..4_usize,
        1..=MOST_FILLED,
        mode,
    )
        .prop_map(
            |(lines, source, is_wide, targets, filtered_out, hidden, towards, filled, mode)| Fill {
                lines,
                source,
                is_wide,
                targets,
                filtered_out,
                hidden,
                towards,
                filled,
                mode,
            },
        )
}

impl Fill {
    fn source_range(&self) -> Range {
        let last = SOURCE + self.source.len() as i64 - 1;
        if self.is_wide {
            Range::new(pos(SOURCE, SOURCE), pos(SOURCE, last))
        } else {
            Range::new(pos(SOURCE, SOURCE), pos(last, SOURCE))
        }
    }

    fn target_range(&self) -> Range {
        let Range { start, end } = self.source_range();
        let (up, down, left, right) = match self.towards {
            0 => (self.filled, 0, 0, 0),
            1 => (0, self.filled, 0, 0),
            2 => (0, 0, self.filled, 0),
            _ => (0, 0, 0, self.filled),
        };
        Range::new(
            CellPos::new(start.row.offset(-up), start.col.offset(-left)),
            CellPos::new(end.row.offset(down), end.col.offset(right)),
        )
    }

    fn book(&self, empty_cells_exist: bool) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (a1, text) in [("Z1", "3"), ("Z2", "10%")] {
            book.set_input(SHEET, CellPos::parse_a1(a1).unwrap(), text)
                .unwrap();
        }
        for &(line, code, bold) in &self.lines {
            let whole = match line {
                Line::Row(row) => Range::new(pos(row, 0), pos(row, i64::MAX)),
                Line::Column(column) => Range::new(pos(0, column), pos(i64::MAX, column)),
            };
            style(&mut book, whole, code, bold);
        }
        let targets = self
            .targets
            .iter()
            .map(|&((row, col), it)| (pos(row, col), it));
        let source = self.source_range();
        let sources = source.positions().zip(self.source.iter().copied());
        for (at, (text, code, bold)) in targets.chain(sources) {
            book.set_input(SHEET, at, text).unwrap();
            style(&mut book, Range::single(at), code, bold);
        }
        if empty_cells_exist {
            for at in self.target_range().positions() {
                if !source.contains(at) && book.input(SHEET, at).is_empty() {
                    book.set_input(SHEET, at, "x").unwrap();
                    book.clear(SHEET, Range::single(at)).unwrap();
                }
            }
        }
        self.hide_rows(&mut book);
        book
    }

    fn hide_rows(&self, book: &mut Workbook) {
        for &row in &self.hidden {
            book.set_rows_hidden(SHEET, Range::single(pos(row, 0)), true)
                .unwrap();
        }
        if !self.filtered_out.contains(&true) {
            return;
        }
        for (row, is_out) in (1..).zip(&self.filtered_out) {
            let text = if *is_out { "out" } else { "in" };
            book.set_input(SHEET, pos(row, FILTERED), text).unwrap();
        }
        let area = Range::new(pos(0, FILTERED), pos(SIDE, FILTERED));
        book.set_input(SHEET, area.start, "Name").unwrap();
        book.toggle_auto_filter(SHEET, area).unwrap();
        let shown = ShownValues {
            values: vec!["in".to_string()],
            blanks: false,
        };
        book.set_column_filter(SHEET, ColIdx::clamped(FILTERED), Some(shown))
            .unwrap();
    }
}

fn style(book: &mut Workbook, range: Range, code: Option<&str>, bold: bool) {
    if let Some(code) = code {
        book.set_number_format(SHEET, range, code).unwrap();
    }
    if bold {
        book.apply_style(SHEET, range, StyleChange::Bold(true))
            .unwrap();
    }
}

fn everything(book: &Workbook) -> Vec<(CellPos, String, CellView)> {
    Range::new(pos(0, 0), pos(SIDE, SIDE))
        .positions()
        .map(|at| (at, book.input(SHEET, at), book.cell(SHEET, at)))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn new_cells_are_filled_as_the_empty_ones_that_exist(fill in fill()) {
        let (mut new, mut existing) = (fill.book(false), fill.book(true));
        let (source, target) = (fill.source_range(), fill.target_range());
        let before = everything(&new);
        prop_assert_eq!(&everything(&existing), &before);

        new.extend(SHEET, source, target, fill.mode).unwrap();
        existing.extend(SHEET, source, target, fill.mode).unwrap();
        let filled = everything(&new);
        prop_assert_eq!(&everything(&existing), &filled);

        for _ in 0..2 {
            new.undo().unwrap();
            prop_assert_eq!(&everything(&new), &before);
            new.redo().unwrap();
            prop_assert_eq!(&everything(&new), &filled);
        }
    }
}
