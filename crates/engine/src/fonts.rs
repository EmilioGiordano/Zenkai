use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use ironcalc::base::types::{Font, FontUnderline, Styles, Worksheet};
use zenkai_types::{FontSize, FontSummary, Range, SheetId, Underline, Uniform};

use crate::error::EngineError;
use crate::model::walk_within;
use crate::workbook::{Workbook, col_i32, row_i32};

// As many cells as the status bar reads from a selection (`MAX_SCANNED` in the app). One
// step is one stored cell, row record, column or run of columns weighed.
pub(crate) const MAX_SUMMARY_STEPS: u64 = 500_000;

pub(crate) fn underline_of(kind: FontUnderline) -> Underline {
    match kind {
        FontUnderline::None => Underline::None,
        FontUnderline::Single => Underline::Single,
        FontUnderline::Double => Underline::Double,
        FontUnderline::SingleAccounting => Underline::SingleAccounting,
        FontUnderline::DoubleAccounting => Underline::DoubleAccounting,
    }
}

impl Workbook {
    // Read off the UI thread when Format Cells opens. `None` when the selection needs more than
    // MAX_SUMMARY_STEPS to read or a cell's format names no font; every setting then opens blank.
    pub fn font_summary(
        &self,
        sheet: SheetId,
        range: Range,
    ) -> Result<Option<FontSummary>, EngineError> {
        let workbook = &self.model.get_model().workbook;
        let worksheet = workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let Some(indexes) = style_indexes(worksheet, range, MAX_SUMMARY_STEPS) else {
            return Ok(None);
        };
        let mut summary: Option<FontSummary> = None;
        for index in indexes {
            let Some(font) = font_of(&workbook.styles, index) else {
                tracing::warn!(index, "cell format names no font");
                return Ok(None);
            };
            summary = Some(match summary {
                None => self.summary_of(font),
                Some(seen) => self.joined(seen, font),
            });
        }
        Ok(summary)
    }

    fn summary_of(&self, font: &Font) -> FontSummary {
        FontSummary {
            name: Uniform::Same(font.name.clone()),
            size: Uniform::Same(FontSize::nearest(font.sz)),
            bold: Uniform::Same(font.b),
            italic: Uniform::Same(font.i),
            underline: Uniform::Same(underline_of(font.u)),
            strike: Uniform::Same(font.strike),
            color: Uniform::Same(self.resolve(&font.color)),
        }
    }

    fn joined(&self, seen: FontSummary, font: &Font) -> FontSummary {
        FontSummary {
            name: seen.name.with(font.name.clone()),
            size: seen.size.with(FontSize::nearest(font.sz)),
            bold: seen.bold.with(font.b),
            italic: seen.italic.with(font.i),
            underline: seen.underline.with(underline_of(font.u)),
            strike: seen.strike.with(font.strike),
            color: seen.color.with(self.resolve(&font.color)),
        }
    }
}

fn font_of(styles: &Styles, index: i32) -> Option<&Font> {
    let format = styles.cell_xfs.get(usize::try_from(index).ok()?)?;
    styles.fonts.get(usize::try_from(format.font_id).ok()?)
}

struct Budget(u64);

impl Budget {
    fn spend(&mut self, steps: u64) -> Option<()> {
        self.0 = self.0.checked_sub(steps)?;
        Some(())
    }
}

// Columns side by side whose cells take the same style when neither they nor their row
// have one.
struct ColumnRun {
    first: i32,
    last: i32,
    width: usize,
    style: i32,
}

// Every style index the cells of `range` read, each as `Worksheet::get_style` reads it: the
// cell's own, else its row's when the row has a format, else its column's. `None` past the
// budget.
pub(crate) fn style_indexes(
    worksheet: &Worksheet,
    range: Range,
    steps: u64,
) -> Option<HashSet<i32>> {
    let mut budget = Budget(steps);
    let rows = row_i32(range.start.row)..=row_i32(range.end.row);
    let mut row_formats: HashMap<i32, Option<i32>> = HashMap::new();
    for row in worksheet.rows.iter().filter(|row| rows.contains(&row.r)) {
        budget.spend(1)?;
        // IronCalc reads the first record of a row and ignores the rest.
        row_formats
            .entry(row.r)
            .or_insert(row.custom_format.then_some(row.s));
    }
    let runs = column_runs(worksheet, range, &mut budget)?;
    let mut scan = StyleScan {
        budget,
        width: usize::from(range.cols()),
        runs,
        row_formats,
        indexes: HashSet::new(),
        row: None,
        row_columns: Vec::new(),
        visited_rows: 0,
    };
    let mut within_budget = true;
    walk_within(&worksheet.sheet_data, range, true, |row, col, cell| {
        if scan.visit(row, col, cell.get_style()).is_some() {
            ControlFlow::Continue(())
        } else {
            within_budget = false;
            ControlFlow::Break(())
        }
    });
    if !within_budget {
        return None;
    }
    scan.finish_row()?;
    let mut formatted_rows: u64 = 0;
    for style in scan.row_formats.into_values().flatten() {
        scan.indexes.insert(style);
        formatted_rows += 1;
    }
    if u64::from(range.rows()) > scan.visited_rows + formatted_rows {
        scan.indexes.extend(scan.runs.iter().map(|run| run.style));
    }
    Some(scan.indexes)
}

fn column_runs(worksheet: &Worksheet, range: Range, budget: &mut Budget) -> Option<Vec<ColumnRun>> {
    let first = col_i32(range.start.col);
    let last = col_i32(range.end.col);
    budget.spend(u64::from(range.cols()))?;
    let mut styles: Vec<Option<i32>> = vec![None; usize::from(range.cols())];
    for col in &worksheet.cols {
        let from = col.min.max(first);
        let to = col.max.min(last);
        if from > to {
            continue;
        }
        budget.spend(u64::from(to.abs_diff(from)) + 1)?;
        // IronCalc reads the first record that holds a column, and a record without a style
        // as the default one.
        for slot in &mut styles[(from - first) as usize..=(to - first) as usize] {
            if slot.is_none() {
                *slot = Some(col.style.unwrap_or(0));
            }
        }
    }
    let mut runs: Vec<ColumnRun> = Vec::new();
    for (column, style) in (first..).zip(styles) {
        let style = style.unwrap_or(0);
        match runs.last_mut() {
            Some(run) if run.style == style => {
                run.last = column;
                run.width += 1;
            }
            _ => runs.push(ColumnRun {
                first: column,
                last: column,
                width: 1,
                style,
            }),
        }
    }
    Some(runs)
}

// Walks the stored cells of a range row by row, columns in order, and for each row adds the
// styles its cells without a record read.
struct StyleScan {
    budget: Budget,
    width: usize,
    runs: Vec<ColumnRun>,
    row_formats: HashMap<i32, Option<i32>>,
    indexes: HashSet<i32>,
    row: Option<i32>,
    row_columns: Vec<i32>,
    visited_rows: u64,
}

impl StyleScan {
    fn visit(&mut self, row: i32, col: i32, style: i32) -> Option<()> {
        if self.row != Some(row) {
            self.finish_row()?;
            self.row = Some(row);
            self.visited_rows += 1;
        }
        self.budget.spend(1)?;
        self.indexes.insert(style);
        self.row_columns.push(col);
        Some(())
    }

    fn finish_row(&mut self) -> Option<()> {
        let Some(row) = self.row.take() else {
            return Some(());
        };
        let row_format = self.row_formats.remove(&row).flatten();
        if self.row_columns.len() < self.width {
            match row_format {
                Some(style) => {
                    self.indexes.insert(style);
                }
                None => {
                    for run in &self.runs {
                        self.budget.spend(1)?;
                        let columns = &self.row_columns;
                        let inside = columns.partition_point(|col| *col <= run.last)
                            - columns.partition_point(|col| *col < run.first);
                        if inside < run.width {
                            self.indexes.insert(run.style);
                        }
                    }
                }
            }
        }
        self.row_columns.clear();
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::SavedSlot;
    use crate::sheet_settings::Carried;
    use crate::workbook::{Engine, evaluated_user_model};
    use ironcalc::base::types::CellXfs;
    use ironcalc::base::{Model, UserModel};
    use zenkai_types::{CellPos, ColIdx, RowIdx};

    #[test]
    fn a_cell_format_that_names_no_font_leaves_the_summary_blank() {
        let mut model = Model::new_empty("Book1", "en", "UTC", "en").unwrap();
        let styles = &mut model.workbook.styles;
        styles.cell_xfs.push(CellXfs {
            font_id: i32::try_from(styles.fonts.len()).unwrap(),
            ..CellXfs::default()
        });
        let hostile = i32::try_from(styles.cell_xfs.len() - 1).unwrap();
        let worksheet = model.workbook.worksheet_mut(0).unwrap();
        worksheet.set_cell_style(2, 1, hostile).unwrap();
        let book = evaluated_user_model(
            UserModel::from_model(model),
            Carried::default(),
            SavedSlot::default(),
            Vec::new(),
        );
        let a1 = Range::single(CellPos::default());
        assert!(book.font_summary(SheetId(0), a1).unwrap().is_some());
        let a1_a2 = Range::new(
            CellPos::default(),
            CellPos::new(RowIdx::clamped(1), ColIdx::default()),
        );
        assert_eq!(book.font_summary(SheetId(0), a1_a2).unwrap(), None);
    }

    #[test]
    fn the_scan_stops_at_its_budget_and_not_before() {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = (1..=10).map(|n| vec![n.to_string()]).collect();
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let column = Range::new(
            CellPos::default(),
            CellPos::new(RowIdx::clamped(9), ColIdx::default()),
        );
        let worksheet = book.model.get_model().workbook.worksheet(0).unwrap();
        let row_records = worksheet.rows.iter().filter(|row| row.r <= 10).count() as u64;
        let column_records = worksheet.cols.iter().filter(|col| col.min <= 1).count() as u64;
        // One step per row record, one for the column, one per column record that holds it
        // and one per stored cell.
        let needed = row_records + 1 + column_records + 10;
        assert!(style_indexes(worksheet, column, needed).is_some());
        assert!(style_indexes(worksheet, column, needed - 1).is_none());
    }
}
