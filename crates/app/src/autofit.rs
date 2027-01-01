use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};

use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{
    CellPos, CellView, ColIdx, DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT, LineAxis, LineSize, MAX_COLS,
    Range, Rotation, RowIdx, SheetId, SheetSizes, ValueKind,
};

use crate::line_size::Lines;

pub const MAX_AUTOFIT_CELLS: usize = 100_000;
const MAX_MERGED_WORK: usize = 4 * MAX_AUTOFIT_CELLS;
const BAND_CELLS: usize = 1_000_000;
const FIT_BAND_ROWS: u32 = 65_536;
pub const AUTOFIT_CHAR_WIDTH: f32 = 7.5;
const CELL_PADDING: f32 = 12.0;
const MIN_FITTED_WIDTH: f32 = 24.0;
const MAX_FITTED_WIDTH: f32 = 600.0;
const LINE_HEIGHT: f32 = 19.0;
const ROW_PADDING: f32 = 4.0;
const MAX_FITTED_LINES: f32 = 20.0;

// The line count is estimated from the text length and the column width. Breaking at word
// boundaries wastes part of each line.
pub fn wrapped_lines(text: &str, column_width: f32) -> f32 {
    let per_line = ((column_width - CELL_PADDING) / AUTOFIT_CHAR_WIDTH).max(1.0);
    text.split('\n')
        .map(|part| {
            (part.chars().count() as f32 * 1.3 / per_line)
                .ceil()
                .max(1.0)
        })
        .sum()
}

pub fn height_of_lines(lines: f32) -> f32 {
    lines.min(MAX_FITTED_LINES) * LINE_HEIGHT + ROW_PADDING
}

// Turned text is as tall as its width times the sine of the angle plus its height times the
// cosine; stacked text is as tall as its longest line, as each one takes a column.
pub fn rotated_height(rotation: Rotation, text: &str) -> Option<f32> {
    match rotation {
        Rotation::Degrees(degrees) => {
            let angle = f32::from(degrees.unsigned_abs()).to_radians();
            let width = longest_line(text) as f32 * AUTOFIT_CHAR_WIDTH;
            let height = text.split('\n').count() as f32 * LINE_HEIGHT;
            Some(width * angle.sin() + height * angle.cos() + ROW_PADDING)
        }
        Rotation::Stacked => Some(longest_line(text) as f32 * LINE_HEIGHT + ROW_PADDING),
        Rotation::Off | Rotation::Kept(_) => None,
    }
}

fn longest_line(text: &str) -> usize {
    text.lines()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0)
}

fn cell_height(view: &CellView, width: f32, default_height: f32) -> f32 {
    let rotated = rotated_height(view.style.rotation, &view.text).unwrap_or(default_height);
    let wraps = view.style.wrap && view.style.rotation != Rotation::Stacked;
    let lines = if wraps && view.kind == ValueKind::Text {
        wrapped_lines(&view.text, width)
    } else {
        1.0
    };
    let wrapped = if lines > 1.0 {
        height_of_lines(lines)
    } else {
        default_height
    };
    default_height.max(rotated).max(wrapped)
}

pub fn column_width_of(characters: usize) -> f32 {
    (characters as f32 * AUTOFIT_CHAR_WIDTH + CELL_PADDING)
        .clamp(MIN_FITTED_WIDTH, MAX_FITTED_WIDTH)
}

// What the sheet's sizes say about its lines, looked up without walking them again for
// every cell.
struct Measures {
    widths: HashMap<ColIdx, f32>,
    default_width: f32,
    row_entries: HashSet<RowIdx>,
    hidden_rows: HashSet<RowIdx>,
    default_height: f32,
}

impl Measures {
    fn of(sizes: &SheetSizes) -> Measures {
        let mut widths = HashMap::new();
        for span in &sizes.columns {
            for col in span.first.get()..=span.last.get() {
                widths.insert(ColIdx::clamped(i64::from(col)), span.width);
            }
        }
        Measures {
            widths,
            default_width: sizes.default_column_width.unwrap_or(DEFAULT_COL_WIDTH),
            row_entries: sizes.rows.iter().map(|(row, _)| *row).collect(),
            hidden_rows: sizes
                .rows
                .iter()
                .filter(|(_, height)| *height <= 0.0)
                .map(|(row, _)| *row)
                .collect(),
            default_height: sizes.default_row_height.unwrap_or(DEFAULT_ROW_HEIGHT),
        }
    }

    fn width(&self, col: ColIdx) -> f32 {
        self.widths.get(&col).copied().unwrap_or(self.default_width)
    }
}

pub fn fit_lines(
    wb: &mut Workbook,
    sheet: SheetId,
    axis: LineAxis,
    lines: &[Lines],
) -> Result<(), EngineError> {
    match axis {
        LineAxis::Row => fit_rows(wb, sheet, lines),
        LineAxis::Column => fit_columns(wb, sheet, lines),
    }
}

fn too_many_merged_areas() -> EngineError {
    EngineError::Rejected(t!("notice.autofit_too_many_merged_areas").to_string())
}

// Reads the filled cells of `range` one band of rows at a time, so memory is bounded by
// BAND_CELLS however large the range is. A band that holds more is halved until it fits.
fn for_each_band(
    wb: &Workbook,
    sheet: SheetId,
    range: Range,
    mut each: impl FnMut(u32, u32, Vec<CellPos>) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let mut first = range.start.row.get();
    let mut band_rows = FIT_BAND_ROWS;
    while first <= range.end.row.get() {
        let (last, cells) = loop {
            let last = first.saturating_add(band_rows - 1).min(range.end.row.get());
            let band = Range::new(
                CellPos::new(RowIdx::clamped(i64::from(first)), range.start.col),
                CellPos::new(RowIdx::clamped(i64::from(last)), range.end.col),
            );
            let cells = wb.filled_cells_within(sheet, band, BAND_CELLS + 1);
            if cells.len() <= BAND_CELLS || band_rows == 1 {
                break (last, cells);
            }
            band_rows /= 2;
        };
        each(first, last, cells)?;
        first = last + 1;
    }
    Ok(())
}

// Each column of the runs gets the width of its longest displayed text. A column with no
// cells or hidden stays as it is.
pub fn fit_columns(
    wb: &mut Workbook,
    sheet: SheetId,
    columns: &[Lines],
) -> Result<(), EngineError> {
    let measures = Measures::of(&wb.sizes(sheet));
    let mut longest: BTreeMap<ColIdx, usize> = BTreeMap::new();
    for run in columns {
        for_each_band(wb, sheet, run.range(), |_, _, cells| {
            for pos in cells {
                let characters = wb.cell(sheet, pos).text.chars().count();
                let entry = longest.entry(pos.col).or_insert(0);
                *entry = (*entry).max(characters);
            }
            Ok(())
        })?;
    }
    let runs: Vec<(ColIdx, ColIdx, f32)> = longest
        .into_iter()
        .filter(|(col, _)| measures.width(*col) > 0.0)
        .map(|(col, characters)| (col, col, column_width_of(characters)))
        .collect();
    wb.set_column_widths(sheet, &runs)
}

// How many merged areas cover each column of the current row, kept as a Fenwick tree of
// differences so that adding or removing an area costs a logarithm of the column count.
struct Coverage {
    tree: Vec<i32>,
}

impl Coverage {
    fn new() -> Coverage {
        Coverage {
            tree: vec![0; usize::from(MAX_COLS) + 2],
        }
    }

    fn add_at(&mut self, col: usize, delta: i32) {
        let mut index = col + 1;
        while index < self.tree.len() {
            self.tree[index] += delta;
            index += index.isolate_lowest_one();
        }
    }

    fn add(&mut self, first: ColIdx, last: ColIdx, delta: i32) {
        self.add_at(usize::from(first.get()), delta);
        self.add_at(usize::from(last.get()) + 1, -delta);
    }

    fn covers(&self, col: ColIdx) -> bool {
        let mut index = usize::from(col.get()) + 1;
        let mut count = 0;
        while index > 0 {
            count += self.tree[index];
            index -= index.isolate_lowest_one();
        }
        count > 0
    }
}

// Cells sorted by row meet the merged areas sorted by first row: each area is added to the
// column coverage when its first row is reached and removed after its last, so the work is
// one step per area added plus a lookup per cell. None when the areas added pass
// `budget`, so a file with more merged areas than that changes no row.
fn outside_merged_within(
    mut cells: Vec<CellPos>,
    mut merged: Vec<Range>,
    budget: usize,
) -> Option<Vec<CellPos>> {
    if merged.is_empty() {
        return Some(cells);
    }
    merged.sort_by_key(|area| area.start.row);
    cells.sort_unstable_by_key(|pos| (pos.row, pos.col));
    let mut next = 0;
    let mut ends: BinaryHeap<Reverse<(RowIdx, ColIdx, ColIdx)>> = BinaryHeap::new();
    let mut coverage = Coverage::new();
    let mut work = 0;
    let mut row = None;
    let mut kept = Vec::with_capacity(cells.len());
    for pos in cells {
        if row != Some(pos.row) {
            row = Some(pos.row);
            while let Some(Reverse((end, first, last))) = ends.peek().copied() {
                if end >= pos.row {
                    break;
                }
                ends.pop();
                coverage.add(first, last, -1);
            }
            while next < merged.len() && merged[next].start.row <= pos.row {
                let area = merged[next];
                if area.end.row >= pos.row {
                    coverage.add(area.start.col, area.end.col, 1);
                    ends.push(Reverse((area.end.row, area.start.col, area.end.col)));
                    work += 1;
                    if work > budget {
                        return None;
                    }
                }
                next += 1;
            }
        }
        if !coverage.covers(pos.col) {
            kept.push(pos);
        }
    }
    Some(kept)
}

fn outside_merged(wb: &Workbook, sheet: SheetId, cells: Vec<CellPos>) -> Option<Vec<CellPos>> {
    outside_merged_within(cells, wb.merged(sheet), MAX_MERGED_WORK)
}

// Each row of the runs gets the height of its tallest wrapped or turned cell, or the sheet's
// own row height when nothing needs more. A row with no cells or hidden stays as it is, and
// a cell in a hidden column or a merged area does not count. Rows are read in bands, and
// only a band with more merged areas than MAX_MERGED_WORK refuses the fit.
pub fn fit_rows(wb: &mut Workbook, sheet: SheetId, rows: &[Lines]) -> Result<(), EngineError> {
    let measures = Measures::of(&wb.sizes(sheet));
    let merged = wb.merged(sheet);
    let mut tallest: BTreeMap<RowIdx, f32> = BTreeMap::new();
    for run in rows {
        for_each_band(wb, sheet, run.range(), |first, last, cells| {
            let touching: Vec<Range> = merged
                .iter()
                .filter(|area| area.start.row.get() <= last && area.end.row.get() >= first)
                .copied()
                .collect();
            let cells = outside_merged_within(cells, touching, MAX_MERGED_WORK)
                .ok_or_else(too_many_merged_areas)?;
            for pos in cells {
                let width = measures.width(pos.col);
                if width <= 0.0 {
                    continue;
                }
                let height = cell_height(&wb.cell(sheet, pos), width, measures.default_height);
                let entry = tallest.entry(pos.row).or_insert(measures.default_height);
                *entry = entry.max(height);
            }
            Ok(())
        })?;
    }
    let heights: Vec<(RowIdx, f32)> = tallest
        .into_iter()
        .filter(|(row, _)| !measures.hidden_rows.contains(row))
        .filter(|(row, height)| {
            measures.row_entries.contains(row) || *height != measures.default_height
        })
        .collect();
    wb.set_row_heights(sheet, &heights)
}

// Excel grows a row with no height of its own to show wrapped or turned text, never for a
// merged cell; with more than MAX_AUTOFIT_CELLS cells in the areas no row changes.
pub fn grow_rows(wb: &mut Workbook, sheet: SheetId, areas: &[Range]) -> Result<(), EngineError> {
    let mut cells: Vec<CellPos> = Vec::new();
    for range in areas {
        let room = MAX_AUTOFIT_CELLS + 1 - cells.len();
        cells.extend(wb.filled_cells_within(sheet, *range, room));
        if cells.len() > MAX_AUTOFIT_CELLS {
            return Ok(());
        }
    }
    let Some(cells) = outside_merged(wb, sheet, cells) else {
        return Ok(());
    };
    let rows: Vec<RowIdx> = cells
        .iter()
        .map(|pos| pos.row)
        .collect::<BTreeSet<RowIdx>>()
        .into_iter()
        .collect();
    let cols: Vec<ColIdx> = cells
        .iter()
        .map(|pos| pos.col)
        .collect::<BTreeSet<ColIdx>>()
        .into_iter()
        .collect();
    let row_sizes: HashMap<RowIdx, LineSize> = rows
        .iter()
        .copied()
        .zip(wb.row_sizes(sheet, &rows))
        .collect();
    let column_widths: HashMap<ColIdx, f32> = cols
        .iter()
        .copied()
        .zip(
            wb.column_sizes(sheet, &cols)
                .into_iter()
                .map(|size| size.pixels),
        )
        .collect();
    let mut tallest: BTreeMap<RowIdx, f32> = BTreeMap::new();
    for pos in cells {
        let row = row_sizes[&pos.row];
        let width = column_widths[&pos.col];
        if row.own || width <= 0.0 {
            continue;
        }
        let height = cell_height(&wb.cell(sheet, pos), width, row.pixels);
        if height > row.pixels {
            let entry = tallest.entry(pos.row).or_insert(height);
            *entry = entry.max(height);
        }
    }
    let grown: Vec<(RowIdx, f32)> = tallest.into_iter().collect();
    wb.fit_row_heights(sheet, &grown)
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{
        CellPos, ColIdx, DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT, LineAxis, Range, Rotation, RowIdx,
        SheetId, StyleChange,
    };

    use super::{
        AUTOFIT_CHAR_WIDTH, MAX_MERGED_WORK, column_width_of, fit_columns, fit_rows, grow_rows,
        height_of_lines, outside_merged_within, rotated_height, wrapped_lines,
    };
    use crate::line_size::Lines;

    const SHEET: SheetId = SheetId(0);

    fn at(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn lines(axis: LineAxis, first: u32, last: u32) -> Lines {
        Lines { axis, first, last }
    }

    fn widths(book: &Workbook) -> Vec<(u16, f32)> {
        let mut widths: Vec<_> = book
            .sizes(SHEET)
            .columns
            .iter()
            .map(|span| (span.first.get(), span.width))
            .collect();
        widths.sort_by_key(|(col, _)| *col);
        widths
    }

    fn heights(book: &Workbook) -> Vec<(u32, f32)> {
        let mut heights: Vec<_> = book
            .sizes(SHEET)
            .rows
            .iter()
            .map(|(row, height)| (row.get(), *height))
            .collect();
        heights.sort_by_key(|(row, _)| *row);
        heights
    }

    fn book_with(cells: &[(&str, &str)]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in cells {
            book.set_input(SHEET, at(cell), text).unwrap();
        }
        book
    }

    #[test]
    fn each_column_fits_its_own_longest_text() {
        let mut book = book_with(&[("A1", "abcd"), ("A2", "ab"), ("B1", "abcdefghij")]);
        fit_columns(&mut book, SHEET, &[lines(LineAxis::Column, 0, 1)]).unwrap();
        assert_eq!(
            widths(&book),
            [
                (0, column_width_of(4).round()),
                (1, column_width_of(10).round())
            ]
        );
        assert!(column_width_of(10) > column_width_of(4));
    }

    #[test]
    fn a_column_without_cells_keeps_its_width() {
        let mut book = book_with(&[("A1", "abcdefghij")]);
        book.set_column_width(SHEET, ColIdx::clamped(2), 200.0)
            .unwrap();
        fit_columns(&mut book, SHEET, &[lines(LineAxis::Column, 0, 3)]).unwrap();
        let widths = widths(&book);
        assert!(widths.contains(&(2, 200.0)), "{widths:?}");
        assert_eq!(widths.len(), 2);
    }

    #[test]
    fn a_hidden_column_stays_hidden() {
        let mut book = book_with(&[("B1", "abcdefghij")]);
        let range = Range::parse_a1("B1:B1048576").unwrap();
        book.set_columns_hidden(SHEET, range, true).unwrap();
        fit_columns(&mut book, SHEET, &[lines(LineAxis::Column, 0, 3)]).unwrap();
        assert_eq!(widths(&book), [(1, 0.0)]);
    }

    #[test]
    fn only_the_columns_of_the_range_are_fitted() {
        let mut book = book_with(&[("A1", "abcdefghij"), ("C1", "abcdefghij")]);
        fit_columns(&mut book, SHEET, &[lines(LineAxis::Column, 2, 2)]).unwrap();
        let fitted: Vec<u16> = widths(&book).iter().map(|(col, _)| *col).collect();
        assert_eq!(fitted, [2]);
    }

    #[test]
    fn separate_runs_of_columns_are_each_fitted_and_the_others_left() {
        let mut book = book_with(&[
            ("A1", "abcdefghij"),
            ("B1", "abcdefghij"),
            ("C1", "abcdefghij"),
        ]);
        let runs = [lines(LineAxis::Column, 0, 0), lines(LineAxis::Column, 2, 2)];
        fit_columns(&mut book, SHEET, &runs).unwrap();
        let fitted: Vec<u16> = widths(&book).iter().map(|(col, _)| *col).collect();
        assert_eq!(fitted, [0, 2]);
    }

    #[test]
    fn a_column_of_numbers_fits_the_text_shown() {
        let mut book = book_with(&[("A1", "1234567")]);
        fit_columns(&mut book, SHEET, &[lines(LineAxis::Column, 0, 0)]).unwrap();
        assert_eq!(widths(&book), [(0, column_width_of(7).round())]);
    }

    fn wrapped(book: &mut Workbook, cell: &str) {
        let pos = at(cell);
        book.apply_style(SHEET, Range::single(pos), StyleChange::Wrap(true))
            .unwrap();
    }

    #[test]
    fn a_wrapped_cell_makes_its_row_as_tall_as_its_lines() {
        let mut book = book_with(&[("A1", "one\ntwo\nthree")]);
        wrapped(&mut book, "A1");
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        assert_eq!(heights(&book), [(0, height_of_lines(3.0).round())]);
    }

    #[test]
    fn a_taller_row_than_its_content_shrinks_to_the_row_height_of_the_sheet() {
        let mut book = book_with(&[("A1", "one")]);
        book.set_row_height(SHEET, RowIdx::clamped(0), 90.0)
            .unwrap();
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        assert_eq!(heights(&book), [(0, DEFAULT_ROW_HEIGHT)]);
        book.set_default_row_height(SHEET, 30.0).unwrap();
        book.set_row_height(SHEET, RowIdx::clamped(0), 90.0)
            .unwrap();
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        assert_eq!(heights(&book), [(0, 30.0)]);
    }

    #[test]
    fn a_row_that_already_fits_gets_no_entry() {
        let mut book = book_with(&[("A1", "one"), ("A2", "two")]);
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 1)]).unwrap();
        assert!(heights(&book).is_empty());
    }

    #[test]
    fn rows_without_cells_and_hidden_rows_stay_as_they_are() {
        let mut book = book_with(&[("A1", "one\ntwo"), ("A3", "one\ntwo")]);
        wrapped(&mut book, "A1");
        wrapped(&mut book, "A3");
        book.set_row_height(SHEET, RowIdx::clamped(3), 80.0)
            .unwrap();
        let hidden = Range::parse_a1("A3:A3").unwrap();
        book.set_rows_hidden(SHEET, hidden, true).unwrap();
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 5)]).unwrap();
        assert_eq!(
            heights(&book),
            [(0, height_of_lines(2.0).round()), (2, 0.0), (3, 80.0)]
        );
    }

    #[test]
    fn a_cell_in_a_hidden_column_does_not_make_its_row_taller() {
        let mut book = book_with(&[("A1", "one\ntwo\nthree"), ("B1", "x")]);
        wrapped(&mut book, "A1");
        let column = Range::parse_a1("A1:A1048576").unwrap();
        book.set_columns_hidden(SHEET, column, true).unwrap();
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        assert_eq!(heights(&book), [(0, DEFAULT_ROW_HEIGHT)]);
    }

    // Typing text with a line break makes IronCalc give the row a taller height of its own, so
    // fitting brings that row back to the default rather than leaving it without an entry.
    #[test]
    fn text_that_does_not_wrap_never_makes_a_row_taller() {
        let mut book = book_with(&[("A1", "one\ntwo")]);
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        assert_eq!(heights(&book), [(0, DEFAULT_ROW_HEIGHT)]);
    }

    #[test]
    fn a_fit_is_one_undo_step() {
        let mut book = book_with(&[("A1", "one\ntwo"), ("A2", "one\ntwo\nthree")]);
        wrapped(&mut book, "A1");
        wrapped(&mut book, "A2");
        let before = book.sizes(SHEET);
        book.as_one_undo_step(|book| fit_rows(book, SHEET, &[lines(LineAxis::Row, 0, 1)]))
            .unwrap();
        assert_eq!(heights(&book).len(), 2);
        book.undo().unwrap();
        assert_eq!(book.sizes(SHEET), before);
    }

    #[test]
    fn a_selection_of_every_row_fits_only_the_rows_with_cells() {
        let mut book = book_with(&[("A1", "one\ntwo")]);
        wrapped(&mut book, "A1");
        let all = lines(LineAxis::Row, 0, zenkai_types::MAX_ROWS - 1);
        fit_rows(&mut book, SHEET, &[all]).unwrap();
        assert_eq!(heights(&book).len(), 1);
    }

    #[test]
    fn a_wide_selection_with_more_filled_cells_than_one_band_holds_is_fitted() {
        let mut book = Workbook::new_empty().unwrap();
        let last = 69_999;
        let rows: Vec<Vec<String>> = (0..=last)
            .map(|row| {
                let mut cells = vec!["x".to_string(); 20];
                if row == last {
                    cells[0] = "one\ntwo".into();
                }
                cells
            })
            .collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        wrapped(&mut book, "A70000");
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, last)]).unwrap();
        assert_eq!(heights(&book).len(), 1);
        assert!(heights(&book)[0].1 > DEFAULT_ROW_HEIGHT);
        fit_columns(&mut book, SHEET, &[lines(LineAxis::Column, 0, 19)]).unwrap();
        let fitted: u16 = book
            .sizes(SHEET)
            .columns
            .iter()
            .map(|span| span.last.get() - span.first.get() + 1)
            .sum();
        assert_eq!(fitted, 20);
    }

    fn turned(book: &mut Workbook, cell: &str, rotation: Rotation) {
        book.apply_style(
            SHEET,
            Range::single(at(cell)),
            StyleChange::Rotation(rotation),
        )
        .unwrap();
    }

    #[test]
    fn turned_text_is_as_tall_as_its_width_times_the_sine_plus_its_height_times_the_cosine() {
        let width = 10.0 * AUTOFIT_CHAR_WIDTH;
        let at_45 = rotated_height(Rotation::Degrees(45), "abcdefghij").unwrap();
        let expected = (width + 19.0) * std::f32::consts::FRAC_1_SQRT_2 + 4.0;
        assert!((at_45 - expected).abs() < 0.01, "{at_45} {expected}");
        assert_eq!(
            at_45,
            rotated_height(Rotation::Degrees(-45), "abcdefghij").unwrap()
        );
        let upright = rotated_height(Rotation::Degrees(90), "abcdefghij").unwrap();
        assert!((upright - (width + 4.0)).abs() < 0.01, "{upright}");
        assert_eq!(
            rotated_height(Rotation::Stacked, "ab\r\n\r\ncde"),
            Some(3.0 * 19.0 + 4.0)
        );
        assert_eq!(rotated_height(Rotation::Off, "abc"), None);
        assert_eq!(rotated_height(Rotation::Kept(200), "abc"), None);
    }

    #[test]
    fn a_stacked_cell_that_wraps_takes_the_height_of_its_longest_line() {
        let mut book = book_with(&[("A1", "ab\ncd\nef\ngh"), ("B1", "x")]);
        turned(&mut book, "A1", Rotation::Stacked);
        wrapped(&mut book, "A1");
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        let wanted = rotated_height(Rotation::Stacked, "ab").unwrap();
        assert_eq!(heights(&book), [(0, wanted)]);
    }

    #[test]
    fn a_row_fits_the_tallest_of_its_turned_and_wrapped_cells() {
        let mut book = book_with(&[("A1", "abcdefghij"), ("B1", "one\ntwo\nthree")]);
        turned(&mut book, "A1", Rotation::Degrees(90));
        wrapped(&mut book, "B1");
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        let turned_height = rotated_height(Rotation::Degrees(90), "abcdefghij").unwrap();
        assert!(turned_height > height_of_lines(3.0));
        assert_eq!(heights(&book), [(0, turned_height.round())]);
    }

    #[test]
    fn turning_grows_default_rows_only_and_undo_takes_it_back() {
        let mut book = book_with(&[("A1", "abcdefghij"), ("A2", "abcdefghij"), ("A3", "x")]);
        book.set_row_height(SHEET, RowIdx::clamped(1), 22.0)
            .unwrap();
        for cell in ["A1", "A2"] {
            turned(&mut book, cell, Rotation::Degrees(45));
        }
        let before = book.sizes(SHEET);
        let areas = [Range::parse_a1("A1:A3").unwrap()];
        book.as_one_undo_step(|book| grow_rows(book, SHEET, &areas))
            .unwrap();
        let grown = heights(&book);
        assert_eq!(grown.len(), 2, "{grown:?}");
        assert_eq!(grown[0].0, 0);
        assert!(grown[0].1 > DEFAULT_ROW_HEIGHT);
        assert_eq!(grown[1], (1, 22.0));
        book.undo().unwrap();
        assert_eq!(book.sizes(SHEET), before);
    }

    #[test]
    fn a_turned_cell_in_a_hidden_column_does_not_grow_its_row() {
        let mut book = book_with(&[("A1", "abcdefghij")]);
        turned(&mut book, "A1", Rotation::Degrees(45));
        let column = Range::parse_a1("A1:A1048576").unwrap();
        book.set_columns_hidden(SHEET, column, true).unwrap();
        grow_rows(&mut book, SHEET, &[Range::parse_a1("A1:A1").unwrap()]).unwrap();
        assert!(heights(&book).is_empty());
    }

    fn overlapping_merges() -> Workbook {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlap.xlsx");
        let mut source = rust_xlsxwriter::Workbook::new();
        let sheet = source.add_worksheet();
        let plain = rust_xlsxwriter::Format::new();
        sheet.merge_range(0, 0, 0, 25, "", &plain).unwrap();
        source.save(&path).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut out);
            for index in 0..archive.len() {
                let mut file = archive.by_index(index).unwrap();
                let name = file.name().unwrap().to_string();
                let mut part = Vec::new();
                std::io::Read::read_to_end(&mut file, &mut part).unwrap();
                if name == "xl/worksheets/sheet1.xml" {
                    let xml = String::from_utf8(part).unwrap();
                    part = xml
                        .replace(r#"<mergeCells count="1">"#, r#"<mergeCells count="2">"#)
                        .replace(
                            r#"<mergeCell ref="A1:Z1"/>"#,
                            r#"<mergeCell ref="A1:Z1"/><mergeCell ref="B1:C1"/>"#,
                        )
                        .into_bytes();
                }
                writer
                    .start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                std::io::Write::write_all(&mut writer, &part).unwrap();
            }
            writer.finish().unwrap();
        }
        std::fs::write(&path, out.into_inner()).unwrap();
        zenkai_engine::open_xlsx(&path).unwrap().workbook
    }

    #[test]
    fn a_cell_in_a_wide_merge_is_found_even_when_a_narrower_merge_sits_inside_it() {
        let mut book = overlapping_merges();
        assert_eq!(book.merged(SHEET).len(), 2);
        book.set_input(SHEET, at("E1"), "abcdefghij").unwrap();
        turned(&mut book, "E1", Rotation::Degrees(45));
        grow_rows(&mut book, SHEET, &[Range::parse_a1("E1:E1").unwrap()]).unwrap();
        assert!(heights(&book).is_empty());
        fit_rows(&mut book, SHEET, &[lines(LineAxis::Row, 0, 0)]).unwrap();
        assert!(heights(&book).is_empty());
    }

    fn merged_area(first: (i64, i64), last: (i64, i64)) -> Range {
        let corner = |(row, col)| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
        Range::new(corner(first), corner(last))
    }

    fn cell_at(row: i64, col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
    }

    #[test]
    fn many_full_height_merges_beside_a_long_column_are_swept_once() {
        let last_row = i64::from(zenkai_types::MAX_ROWS) - 1;
        let merged: Vec<Range> = (1..16_384)
            .map(|col| merged_area((0, col), (last_row, col)))
            .collect();
        let cells: Vec<CellPos> = (0..100_000).map(|row| cell_at(row, 0)).collect();
        let budget = merged.len();
        let kept = outside_merged_within(cells.clone(), merged, budget).unwrap();
        assert_eq!(kept.len(), cells.len());
    }

    #[test]
    fn a_merge_on_every_row_beside_a_few_tall_ones_fits_the_budget() {
        let rows = 100_000;
        let mut merged: Vec<Range> = (0..rows)
            .map(|row| merged_area((row, 1), (row, 2)))
            .collect();
        merged.extend((0..10).map(|tall| merged_area((0, 10 + tall), (rows - 1, 10 + tall))));
        let cells: Vec<CellPos> = (0..rows)
            .flat_map(|row| [cell_at(row, 0), cell_at(row, 1)])
            .collect();
        let kept = outside_merged_within(cells, merged, MAX_MERGED_WORK).unwrap();
        assert_eq!(kept.len(), rows as usize);
        assert!(kept.iter().all(|pos| pos.col == ColIdx::clamped(0)));
    }

    #[test]
    fn three_merges_on_each_of_seventy_thousand_rows_fit_the_budget() {
        let rows = 70_000;
        let merged: Vec<Range> = (0..rows)
            .flat_map(|row| (0..3).map(move |n| merged_area((row, 1 + 2 * n), (row, 2 + 2 * n))))
            .collect();
        let cells: Vec<CellPos> = (0..rows).map(|row| cell_at(row, 0)).collect();
        let kept = outside_merged_within(cells, merged, MAX_MERGED_WORK).unwrap();
        assert_eq!(kept.len(), rows as usize);
    }

    #[test]
    fn more_areas_than_the_budget_give_none() {
        let merged: Vec<Range> = (0..500)
            .map(|row| merged_area((row, row), (row + 500, row)))
            .collect();
        let cells: Vec<CellPos> = (0..500).map(|row| cell_at(row, 900)).collect();
        assert!(outside_merged_within(cells.clone(), merged.clone(), 499).is_none());
        assert!(outside_merged_within(cells, merged, 500).is_some());
    }

    #[test]
    fn the_cells_a_merge_covers_are_dropped_row_by_row() {
        let merged = vec![merged_area((1, 1), (3, 2)), merged_area((0, 5), (0, 6))];
        let cells = vec![
            cell_at(0, 1),
            cell_at(0, 5),
            cell_at(1, 1),
            cell_at(1, 2),
            cell_at(3, 2),
            cell_at(3, 3),
            cell_at(4, 1),
        ];
        let kept = outside_merged_within(cells, merged, 100).unwrap();
        assert_eq!(kept, [cell_at(0, 1), cell_at(3, 3), cell_at(4, 1)]);
    }

    #[test]
    fn a_nested_or_overlapping_merge_does_not_hide_the_wider_one() {
        let merged = vec![merged_area((0, 0), (0, 25)), merged_area((0, 1), (0, 2))];
        let kept = outside_merged_within(vec![cell_at(0, 4), cell_at(0, 30)], merged, 100);
        assert_eq!(kept, Some(vec![cell_at(0, 30)]));
    }

    #[test]
    fn the_estimates_grow_with_the_text_and_shrink_with_the_column() {
        assert_eq!(wrapped_lines("short", DEFAULT_COL_WIDTH), 1.0);
        assert_eq!(wrapped_lines("a\nb\nc", DEFAULT_COL_WIDTH), 3.0);
        let long = "word ".repeat(30);
        assert!(wrapped_lines(&long, DEFAULT_COL_WIDTH) > wrapped_lines(&long, 300.0));
        assert_eq!(column_width_of(0), 24.0);
        assert_eq!(column_width_of(10_000), 600.0);
        assert_eq!(column_width_of(10), 10.0 * AUTOFIT_CHAR_WIDTH + 12.0);
        assert_eq!(height_of_lines(100.0), height_of_lines(20.0));
    }
}
