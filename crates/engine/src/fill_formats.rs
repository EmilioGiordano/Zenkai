// The format the fill handle gives each cell: the whole one of the source cell it repeats, also
// where a series sets the value, as in Excel.

use ironcalc::base::number_format::get_num_fmt_str;
use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::inputs_plan::{array_split_by, splits_an_array};
use crate::workbook::{Workbook, col_i32, rejected, row_i32};

#[derive(Clone, Copy)]
pub(crate) struct SourceFormat {
    pub style: i32,
    // What the contents are entered under: a formula or a number of a cell formatted as Text
    // later would be entered as text, so it goes in as General and gets `style` once written.
    pub entered_under: i32,
    pub is_formula: bool,
}

impl Workbook {
    pub(crate) fn source_formats(
        &self,
        sheet: SheetId,
        line: impl Iterator<Item = CellPos>,
    ) -> Result<Vec<SourceFormat>, EngineError> {
        let model = self.model.get_model();
        let ws = worksheet(model, sheet)?;
        let styles = &model.workbook.styles;
        let is_text_format = |style: i32| {
            usize::try_from(style)
                .ok()
                .and_then(|index| styles.cell_xfs.get(index))
                .is_some_and(|xf| get_num_fmt_str(xf.num_fmt_id, &styles.num_fmts) == "@")
        };
        Ok(line
            .map(|pos| {
                let (row, col) = (row_i32(pos.row), col_i32(pos.col));
                let (cell, style) = (ws.cell(row, col), ws.get_style(row, col));
                let is_formula = cell.and_then(Cell::get_formula).is_some();
                let is_value = matches!(
                    cell,
                    Some(
                        Cell::NumberCell { .. } | Cell::BooleanCell { .. } | Cell::ErrorCell { .. }
                    )
                );
                let as_general = is_formula || (is_value && is_text_format(style));
                SourceFormat {
                    style,
                    entered_under: if as_general { 0 } else { style },
                    is_formula,
                }
            })
            .collect())
    }

    // Asked before a fill writes any format, so one that would be refused changes nothing.
    pub(crate) fn check_whole_arrays(
        &self,
        sheet: SheetId,
        lines: &[Range],
    ) -> Result<(), EngineError> {
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        if lines
            .iter()
            .any(|line| array_split_by(sheet_data, *line).is_some())
        {
            return Err(splits_an_array());
        }
        Ok(())
    }

    // The cells of `lines`, which lie in `area`.
    pub(crate) fn give_styles(
        &mut self,
        sheet: SheetId,
        area: Range,
        lines: &[Range],
        style_at: impl Fn(CellPos) -> i32,
    ) -> Result<(), EngineError> {
        if lines.is_empty() {
            return Ok(());
        }
        let _span = tracing::info_span!("fill_styles").entered();
        let cells = lines
            .iter()
            .flat_map(|line| line.positions())
            .map(|pos| (row_i32(pos.row), col_i32(pos.col), style_at(pos)));
        self.model
            .write_within(sheet, area, |model| {
                model.set_cells_style_index(sheet.0, cells)
            })
            .map_err(rejected)
    }
}
