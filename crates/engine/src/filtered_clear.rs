// Clear All over whole columns while a filter hides rows. As in Excel, the rows it hides keep
// what they show, and every row it shows loses its formats in the columns, below the data
// too. The columns lose their styles as entries and the cells as cells, so the work follows
// what the sheet holds: a hidden cell gets a style of its own only where its column's style
// was all it showed, and a hidden row's style stays a row style.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use ironcalc::base::types::{Cell, Worksheet};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook, area, col_i32};

// A cell the clear gives a style costs its place in the sheet, a `Cell` and its column in row
// vectors that can hold twice what they use, and its old style, an `Option<i32>` that the undo
// step and the queue of diffs sent out each keep (`FillStyle`).
const WRITTEN_CELL_BYTES: u64 =
    (2 * (size_of::<Cell>() + size_of::<i32>()) + 2 * size_of::<Option<i32>>()) as u64;
const WRITTEN_CELLS_BUDGET_BYTES: u64 = 256 * 1024 * 1024;
const MAX_WRITTEN_CELLS: u64 = WRITTEN_CELLS_BUDGET_BYTES / WRITTEN_CELL_BYTES;

// Cells along one row given one style, 1-based.
#[derive(Debug, PartialEq, Eq)]
struct StyleRun {
    row: i32,
    first_column: i32,
    last_column: i32,
    style: i32,
}

impl StyleRun {
    fn cells(&self) -> Range {
        let row = RowIdx::clamped(i64::from(self.row) - 1);
        let column = |column: i32| ColIdx::clamped(i64::from(column) - 1);
        Range::new(
            CellPos::new(row, column(self.first_column)),
            CellPos::new(row, column(self.last_column)),
        )
    }

    fn len(&self) -> u64 {
        u64::from(self.first_column.abs_diff(self.last_column)) + 1
    }
}

// Neighbouring columns that take one style from their entries.
#[derive(Debug, PartialEq, Eq)]
struct Segment {
    columns: RangeInclusive<i32>,
    style: i32,
}

fn cell_count(runs: &[StyleRun]) -> u64 {
    runs.iter().map(StyleRun::len).sum()
}

fn is_spill(cell: &Cell) -> bool {
    matches!(cell, Cell::SpillCell(_))
}

// The style the first entry of each row gives its cells. A row marked as formatted gives its
// style even when it is 0, and then its columns' styles never show (`Worksheet::get_style`).
fn row_styles(ws: &Worksheet) -> HashMap<i32, Option<i32>> {
    let mut styles = HashMap::new();
    for row in &ws.rows {
        styles
            .entry(row.r)
            .or_insert(row.custom_format.then_some(row.s));
    }
    styles
}

// The columns of `columns` that take a style from their entries, joined where it holds.
fn styled_columns(
    ws: &Worksheet,
    columns: &RangeInclusive<i32>,
) -> Result<Vec<Segment>, EngineError> {
    let styles = ws
        .column_styles(*columns.start(), *columns.end())
        .map_err(EngineError::Rejected)?;
    let mut segments: Vec<Segment> = Vec::new();
    for (column, style) in columns.clone().zip(styles) {
        match segments.last_mut() {
            Some(last) if *last.columns.end() + 1 == column && last.style == style => {
                last.columns = *last.columns.start()..=column;
            }
            _ if style == 0 => {}
            _ => segments.push(Segment {
                columns: column..=column,
                style,
            }),
        }
    }
    Ok(segments)
}

// The runs along `row` of each segment, given its style, cut around the cells that `stays`
// says keep their own.
fn push_runs(
    ws: &Worksheet,
    row: i32,
    segments: &[Segment],
    stays: impl Fn(&Cell, i32) -> bool,
    runs: &mut Vec<StyleRun>,
) {
    let mut cells = ws.sheet_data.row_cells(row).peekable();
    for segment in segments {
        let (first, last) = (*segment.columns.start(), *segment.columns.end());
        let mut from = first;
        while cells.next_if(|&(column, _)| column < first).is_some() {}
        while let Some((column, cell)) = cells.next_if(|&(column, _)| column <= last) {
            if stays(cell, segment.style) {
                if from < column {
                    runs.push(StyleRun {
                        row,
                        first_column: from,
                        last_column: column - 1,
                        style: segment.style,
                    });
                }
                from = column + 1;
            }
        }
        if from <= last {
            runs.push(StyleRun {
                row,
                first_column: from,
                last_column: last,
                style: segment.style,
            });
        }
    }
}

// The cells of the skipped `rows` that show their column's style and nothing of their own or of
// their row, which clearing the column styles would change, as runs to give that style. A spill
// cell showing its column's style is among them: clearing its anchor removes it. `None` past
// `limit` cells.
fn kept_runs(
    ws: &Worksheet,
    rows: &[i32],
    segments: &[Segment],
    row_styles: &HashMap<i32, Option<i32>>,
    limit: u64,
) -> Option<Vec<StyleRun>> {
    let mut runs = Vec::new();
    let mut cells = 0;
    for &row in rows {
        if row_styles.get(&row).copied().flatten().is_some() {
            continue;
        }
        let from = runs.len();
        let stays = |cell: &Cell, style: i32| !is_spill(cell) || cell.get_style() != style;
        push_runs(ws, row, segments, stays, &mut runs);
        cells += cell_count(&runs[from..]);
        if cells > limit {
            return None;
        }
    }
    Some(runs)
}

// The cells of `columns` without a style of their own in the rows not skipped that have a row
// style, which keeps showing once the columns lose theirs, as runs to give style 0.
fn shown_row_style_runs(
    ws: &Worksheet,
    row_styles: &HashMap<i32, Option<i32>>,
    skipped: impl Fn(i32) -> bool,
    columns: &RangeInclusive<i32>,
    stays: impl Fn(&Cell) -> bool,
) -> Vec<StyleRun> {
    let whole = [Segment {
        columns: columns.clone(),
        style: 0,
    }];
    let mut runs = Vec::new();
    for (&row, style) in row_styles {
        if style.is_some_and(|style| style != 0) && !skipped(row) {
            push_runs(ws, row, &whole, |cell, _| stays(cell), &mut runs);
        }
    }
    runs
}

// The cells of the rows not skipped that have a style of their own in `columns`, as runs to
// clear.
fn shown_cell_runs(
    ws: &Worksheet,
    columns: &RangeInclusive<i32>,
    skipped: impl Fn(i32) -> bool,
) -> Vec<StyleRun> {
    let mut runs: Vec<StyleRun> = Vec::new();
    for row in ws.sheet_data.rows().filter(|row| !skipped(*row)) {
        let styled = ws
            .sheet_data
            .row_cells(row)
            .filter(|(column, cell)| columns.contains(column) && cell.get_style() != 0);
        let first = runs.len();
        for (column, _) in styled {
            match runs[first..].last_mut() {
                Some(run) if run.last_column + 1 == column => run.last_column = column,
                _ => runs.push(StyleRun {
                    row,
                    first_column: column,
                    last_column: column,
                    style: 0,
                }),
            }
        }
    }
    runs
}

impl Workbook {
    // `range` spans whole columns and `skipped` holds the rows of it the filter hides,
    // 0-based. One undo step; every check runs before the first write, so a refusal leaves
    // the workbook and its history as they were.
    pub(crate) fn clear_filtered_columns(
        &mut self,
        sheet: SheetId,
        range: Range,
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        let skipped_row = |row: i32| u32::try_from(row - 1).is_ok_and(|row| skipped.contains(&row));
        let mut skipped_rows: Vec<i32> = skipped
            .iter()
            .filter_map(|row| i32::try_from(*row).ok())
            .map(|row| row + 1)
            .collect();
        skipped_rows.sort_unstable();
        let columns = col_i32(range.start.col)..=col_i32(range.end.col);
        let whole_sheet = range.start.col == ColIdx::default() && range.end.col == ColIdx::LAST;
        let too_many = || {
            EngineError::Rejected(format!(
                "Clear All here would give more than {MAX_WRITTEN_CELLS} cells a format of \
                 their own; clear the filter or select fewer columns first"
            ))
        };
        let ws = worksheet(self.model.get_model(), sheet)?;
        let row_styles = row_styles(ws);
        let segments = styled_columns(ws, &columns)?;
        let kept = kept_runs(ws, &skipped_rows, &segments, &row_styles, MAX_WRITTEN_CELLS)
            .ok_or_else(too_many)?;
        // Over the whole sheet the rows shown lose their styles; elsewhere they keep them, so
        // the cells of the columns get style 0. A spill cell may go with its anchor, so it is
        // counted among them.
        if !whole_sheet {
            let shown = shown_row_style_runs(ws, &row_styles, skipped_row, &columns, |cell| {
                !is_spill(cell)
            });
            if cell_count(&kept) + cell_count(&shown) > MAX_WRITTEN_CELLS {
                return Err(too_many());
            }
        }
        self.as_one_undo_step(|book| {
            book.clear(sheet, range)?;
            let ws = worksheet(book.model.get_model(), sheet)?;
            let mut runs = shown_cell_runs(ws, &columns, skipped_row);
            let mut styled_rows: Vec<i32> = Vec::new();
            if whole_sheet {
                styled_rows.extend(
                    row_styles
                        .iter()
                        .filter(|(row, style)| style.is_some() && !skipped_row(**row))
                        .map(|(row, _)| *row),
                );
            } else {
                runs.extend(shown_row_style_runs(
                    ws,
                    &row_styles,
                    skipped_row,
                    &columns,
                    |_| true,
                ));
            }
            for run in runs.iter().chain(&kept) {
                let cells = run.cells();
                book.model
                    .write_within(sheet, cells, |model| {
                        model.fill_style_index(run.style, &area(sheet, cells))
                    })
                    .map_err(EngineError::Rejected)?;
            }
            book.model
                .edit_keeping_cells(|model| {
                    if !styled_rows.is_empty() {
                        model.clear_row_styles(sheet.0, &styled_rows)?;
                    }
                    model.clear_column_styles(sheet.0, *columns.start(), *columns.end())
                })
                .map_err(EngineError::Rejected)?;
            book.model.count_number_format_edit();
            book.model.count_style_edit();
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use ironcalc::base::Model;
    use ironcalc::base::types::{Col, Row, Worksheet};

    use super::{Segment, StyleRun, kept_runs, row_styles, styled_columns};

    fn entry(r: i32, custom_format: bool, s: i32) -> Row {
        Row {
            r,
            height: 15.0,
            custom_format,
            custom_height: false,
            s,
            hidden: true,
        }
    }

    fn column(min: i32, max: i32, style: Option<i32>) -> Col {
        Col {
            min,
            max,
            width: 10.0,
            custom_width: true,
            hidden: false,
            style,
        }
    }

    fn run(row: i32, first_column: i32, last_column: i32, style: i32) -> StyleRun {
        StyleRun {
            row,
            first_column,
            last_column,
            style,
        }
    }

    const HIDDEN: [i32; 4] = [2, 3, 4, 5];
    const COLUMNS: std::ops::RangeInclusive<i32> = 1..=7;

    // Row 2 has no entry, row 3's first entry marks it formatted with style 0 (its second
    // would give 7), row 4's gives 8 and row 5's says nothing of its style. B and C take 5
    // from the first entry that covers them, D to F take 6 and G none. B1 spills down B and D1
    // down D with style 0; B2 shows its column's style through a spill cell of that style, D2
    // a style of its own.
    fn sheet() -> Model<'static> {
        let mut model = Model::new_empty("kept", "en", "UTC", "en").unwrap();
        model
            .set_user_input(0, 1, 2, "=SEQUENCE(5)".to_string())
            .unwrap();
        model
            .set_user_input(0, 1, 4, "=SEQUENCE(2)".to_string())
            .unwrap();
        model.set_user_input(0, 4, 5, "own".to_string()).unwrap();
        model.evaluate();
        let ws = &mut model.workbook.worksheets[0];
        ws.set_cell_style(2, 2, 5).unwrap();
        ws.set_cell_style(2, 4, 9).unwrap();
        ws.set_cell_style(4, 5, 0).unwrap();
        ws.rows = vec![
            entry(3, true, 0),
            entry(3, true, 7),
            entry(4, true, 8),
            entry(5, false, 3),
        ];
        ws.cols = vec![
            column(2, 3, Some(5)),
            column(3, 6, Some(6)),
            column(7, 9, None),
        ];
        model
    }

    fn shown(ws: &Worksheet) -> HashMap<(i32, i32), i32> {
        HIDDEN
            .iter()
            .flat_map(|row| COLUMNS.map(move |column| (*row, column)))
            .map(|(row, column)| ((row, column), ws.get_style(row, column)))
            .collect()
    }

    #[test]
    fn hidden_cells_keep_what_they_showed_once_the_columns_lose_their_styles() {
        let mut model = sheet();
        let ws = &model.workbook.worksheets[0];
        let before = shown(ws);
        let segments = styled_columns(ws, &COLUMNS).unwrap();
        assert_eq!(
            segments,
            [
                Segment {
                    columns: 2..=3,
                    style: 5
                },
                Segment {
                    columns: 4..=6,
                    style: 6
                }
            ]
        );
        let styles = row_styles(ws);
        let kept = kept_runs(ws, &HIDDEN, &segments, &styles, 100).unwrap();
        assert_eq!(
            kept,
            [
                run(2, 2, 3, 5),
                run(2, 5, 6, 6),
                run(5, 3, 3, 5),
                run(5, 4, 6, 6)
            ]
        );

        // In the order the clear goes: the anchors in row 1, then the column styles.
        let ws = &mut model.workbook.worksheets[0];
        for row in HIDDEN {
            ws.cell_clear_spill(row, 2).unwrap();
        }
        ws.cell_clear_spill(2, 4).unwrap();
        for column in &mut ws.cols {
            column.style = None;
        }
        for run in &kept {
            for column in run.first_column..=run.last_column {
                ws.set_cell_style(run.row, column, run.style).unwrap();
            }
        }
        assert_eq!(shown(ws), before);
    }

    #[test]
    fn kept_cells_stop_past_the_limit() {
        let model = sheet();
        let ws = &model.workbook.worksheets[0];
        let segments = styled_columns(ws, &COLUMNS).unwrap();
        let styles = row_styles(ws);
        assert!(kept_runs(ws, &HIDDEN, &segments, &styles, 8).is_some());
        assert!(kept_runs(ws, &HIDDEN, &segments, &styles, 7).is_none());
    }
}
