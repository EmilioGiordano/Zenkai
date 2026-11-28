// Clear All over whole columns while a filter hides rows. As in Excel, the rows it hides keep
// their formats, and every row it shows loses the columns' styles, below the data too: the
// columns are cleared whole, and the formats the hidden rows showed are written back.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;

use ironcalc::base::types::{Cell, Worksheet};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::error::EngineError;
use crate::workbook::{Engine, MAX_STYLED_CELLS, Workbook, area, col_i32};

// Cells down one column that showed one style, 1-based.
#[derive(Debug, PartialEq, Eq)]
struct StyleRun {
    column: i32,
    first_row: i32,
    last_row: i32,
    style: i32,
}

impl StyleRun {
    fn cells(&self) -> Range {
        let column = ColIdx::clamped(i64::from(self.column) - 1);
        let row = |row: i32| RowIdx::clamped(i64::from(row) - 1);
        Range::new(
            CellPos::new(row(self.first_row), column),
            CellPos::new(row(self.last_row), column),
        )
    }
}

// The style index each cell of `rows` (1-based, sorted) in `columns` shows where it is not the
// default, by column and row: its own, else its row's, else its column's, read as IronCalc
// reads them. These are the cells clearing the columns whole changes. `None` past `limit`.
fn shown_formats(
    ws: &Worksheet,
    rows: &[i32],
    columns: RangeInclusive<i32>,
    limit: usize,
) -> Option<BTreeMap<(i32, i32), i32>> {
    let mut row_styles: HashMap<i32, i32> = HashMap::new();
    for row in &ws.rows {
        if rows.binary_search(&row.r).is_ok() {
            let style = if row.custom_format { row.s } else { 0 };
            row_styles.entry(row.r).or_insert(style);
        }
    }
    // A column takes the style of the first entry that covers it.
    let mut covered = HashSet::new();
    let mut column_styles = Vec::new();
    for entry in &ws.cols {
        for column in entry.min.max(*columns.start())..=entry.max.min(*columns.end()) {
            if covered.insert(column)
                && let Some(style) = entry.style.filter(|style| *style != 0)
            {
                column_styles.push((column, style));
            }
        }
    }
    let mut shown = BTreeMap::new();
    for &row in rows {
        let own = |column: i32| ws.sheet_data.get(row, column).map(Cell::get_style);
        let cells: Vec<(i32, i32)> = match row_styles.get(&row).copied().unwrap_or(0) {
            0 => ws
                .sheet_data
                .row_cells(row)
                .filter(|(column, _)| columns.contains(column))
                .map(|(column, cell)| (column, cell.get_style()))
                .chain(
                    column_styles
                        .iter()
                        .filter(|(column, _)| own(*column).is_none())
                        .copied(),
                )
                .collect(),
            row_style => columns
                .clone()
                .map(|column| (column, own(column).unwrap_or(row_style)))
                .collect(),
        };
        for (column, style) in cells.into_iter().filter(|(_, style)| *style != 0) {
            if shown.len() == limit {
                return None;
            }
            shown.insert((column, row), style);
        }
    }
    Some(shown)
}

fn style_runs(shown: &BTreeMap<(i32, i32), i32>) -> Vec<StyleRun> {
    let mut runs: Vec<StyleRun> = Vec::new();
    for (&(column, row), &style) in shown {
        match runs.last_mut() {
            Some(run) if run.column == column && run.last_row + 1 == row && run.style == style => {
                run.last_row = row;
            }
            _ => runs.push(StyleRun {
                column,
                first_row: row,
                last_row: row,
                style,
            }),
        }
    }
    runs
}

impl Workbook {
    // `range` spans whole columns and `skipped` holds the rows of it the filter hides,
    // 0-based. One undo step.
    pub(crate) fn clear_filtered_columns(
        &mut self,
        sheet: SheetId,
        range: Range,
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        let mut rows: Vec<i32> = skipped
            .iter()
            .filter_map(|row| i32::try_from(*row).ok())
            .map(|row| row + 1)
            .collect();
        rows.sort_unstable();
        let columns = col_i32(range.start.col)..=col_i32(range.end.col);
        let ws = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let limit = usize::try_from(MAX_STYLED_CELLS).unwrap_or(usize::MAX);
        let shown = shown_formats(ws, &rows, columns, limit).ok_or_else(|| {
            EngineError::Rejected(format!(
                "the filter hides more than {MAX_STYLED_CELLS} formatted cells in these \
                 columns, which Clear All would have to keep; clear the filter first"
            ))
        })?;
        let runs = style_runs(&shown);
        self.as_one_undo_step(|book| {
            book.clear_formats(sheet, range)?;
            for run in &runs {
                let cells = run.cells();
                book.model
                    .write_within(sheet, cells, |model| {
                        model.fill_style_index(run.style, &area(sheet, cells))
                    })
                    .map_err(EngineError::Rejected)?;
            }
            book.clear(sheet, range)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ironcalc::base::Model;
    use ironcalc::base::types::{Col, Row};

    use super::{StyleRun, shown_formats, style_runs};

    fn hidden(r: i32, custom_format: bool, s: i32) -> Row {
        Row {
            r,
            height: 15.0,
            custom_format,
            custom_height: false,
            s,
            hidden: true,
        }
    }

    // Row 3's first entry gives it a style; C takes the style of the first column entry that
    // covers it; B3 holds a cell of its own without a style.
    #[test]
    fn hidden_cells_show_their_own_style_then_their_rows_then_their_columns() {
        let mut model = Model::new_empty("kept", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 2, 1, "own".to_string()).unwrap();
        let ws = &mut model.workbook.worksheets[0];
        ws.set_cell_style(2, 1, 4).unwrap();
        ws.set_cell_style(3, 2, 0).unwrap();
        ws.rows = vec![hidden(2, false, 0), hidden(3, true, 7), hidden(3, false, 0)];
        ws.cols = vec![
            Col {
                min: 2,
                max: 3,
                width: 10.0,
                custom_width: false,
                hidden: false,
                style: Some(5),
            },
            Col {
                min: 3,
                max: 9,
                width: 10.0,
                custom_width: false,
                hidden: false,
                style: Some(6),
            },
        ];
        let shown = shown_formats(&model.workbook.worksheets[0], &[2, 3], 1..=4, 100).unwrap();
        let expected: BTreeMap<(i32, i32), i32> = [
            ((1, 2), 4),
            ((2, 2), 5),
            ((3, 2), 5),
            ((4, 2), 6),
            ((1, 3), 7),
            ((3, 3), 7),
            ((4, 3), 7),
        ]
        .into_iter()
        .collect();
        assert_eq!(shown, expected);
        assert_eq!(
            shown_formats(&model.workbook.worksheets[0], &[2, 3], 1..=4, 7),
            Some(expected)
        );
        assert_eq!(
            shown_formats(&model.workbook.worksheets[0], &[2, 3], 1..=4, 6),
            None
        );
    }

    #[test]
    fn runs_go_down_a_column_while_the_rows_follow_and_the_style_holds() {
        let shown: BTreeMap<(i32, i32), i32> = [
            ((2, 3), 5),
            ((2, 4), 5),
            ((2, 5), 6),
            ((2, 7), 6),
            ((3, 8), 6),
        ]
        .into_iter()
        .collect();
        let run = |column, first_row, last_row, style| StyleRun {
            column,
            first_row,
            last_row,
            style,
        };
        assert_eq!(
            style_runs(&shown),
            [
                run(2, 3, 4, 5),
                run(2, 5, 5, 6),
                run(2, 7, 7, 6),
                run(3, 8, 8, 6)
            ]
        );
    }
}
