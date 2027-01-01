use std::collections::HashMap;

use crate::{
    expressions::types::CellReferenceIndex,
    model::{Model, UnitsStyles},
    units::FormattedCell,
};

// 1 MB of keys at 4 bytes a style, a few thousand times what a sheet with a hundred formats
// needs. A fill that meets more combinations than that starts again with none.
// Small in the crate's own tests, so that a few cells pass it.
const MAX_KNOWN_STYLES: usize = if cfg!(test) { 16 } else { 256 * 1024 };

/// The styles the cells of a fill get from one shared formula, which depend only on the style
/// each cell has and on the ones of the cells its formula takes a number format from.
pub(crate) struct FormulaStyles {
    sheet: u32,
    formula_index: i32,
    formatted: Vec<FormattedCell>,
    by_styles: HashMap<Vec<Option<i32>>, i32>,
    known_styles: usize,
    met: Vec<Option<i32>>,
    units: UnitsStyles,
}

impl FormulaStyles {
    pub(crate) fn new(model: &Model, sheet: u32, formula_index: i32) -> FormulaStyles {
        FormulaStyles {
            sheet,
            formula_index,
            formatted: model.formatted_cells(sheet, formula_index),
            by_styles: HashMap::new(),
            known_styles: 0,
            met: Vec::new(),
            units: UnitsStyles::new(),
        }
    }

    /// The style of the cell at (`row`, `column`) once it holds the formula.
    pub(crate) fn style_at(
        &mut self,
        model: &mut Model,
        row: i32,
        column: i32,
    ) -> Result<i32, String> {
        let own = model.get_cell_style_index(self.sheet, row, column)?;
        self.met.clear();
        self.met.push(Some(own));
        self.met.extend(self.formatted.iter().map(|cell| {
            let CellReferenceIndex { sheet, row, column } = cell.at(row, column);
            model.get_cell_style_index(sheet, row, column).ok()
        }));
        if let Some(style) = self.by_styles.get(&self.met) {
            return Ok(*style);
        }
        let cell = CellReferenceIndex {
            sheet: self.sheet,
            row,
            column,
        };
        let style = model.style_with_formula(&cell, self.formula_index, own, &mut self.units)?;
        if self.known_styles + self.met.len() > MAX_KNOWN_STYLES {
            self.by_styles.clear();
            self.known_styles = 0;
        }
        self.known_styles += self.met.len();
        self.by_styles.insert(self.met.clone(), style);
        Ok(style)
    }
}

/// The styles the cells of a fill have, without the quote prefix that only a text keeps.
#[derive(Default)]
pub(crate) struct UnquotedStyles {
    by_style: HashMap<i32, i32>,
}

impl UnquotedStyles {
    /// The style of the cell at (`row`, `column`) once it holds no text.
    pub(crate) fn style_at(
        &mut self,
        model: &mut Model,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<i32, String> {
        let own = model.get_cell_style_index(sheet, row, column)?;
        let styles = &mut model.workbook.styles;
        if !styles.style_is_quote_prefix(own) {
            return Ok(own);
        }
        if let Some(style) = self.by_style.get(&own) {
            return Ok(*style);
        }
        let style = styles.get_style_without_quote_prefix(own)?;
        self.by_style.insert(own, style);
        Ok(style)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn more_styles_than_are_kept_start_again_and_give_the_same() {
        let mut model = Model::new_empty("model", "en", "UTC", "en").unwrap();
        // Each row reads a cell with a format of its own.
        for row in 1..=10 {
            let mut style = model.get_style_for_cell(0, row, 1).unwrap();
            style.num_fmt = format!("0.{}", "0".repeat(row as usize));
            model.set_cell_style(0, row, 1, &style).unwrap();
        }
        model.set_user_input(0, 1, 2, "=A1".to_string()).unwrap();
        let mut styles = FormulaStyles::new(&model, 0, 0);
        let mut given = Vec::new();
        // The cell's own style and the one it reads: two to a row.
        for row in 1..=8 {
            given.push(styles.style_at(&mut model, row, 2).unwrap());
            assert_eq!(styles.known_styles, 2 * row as usize);
        }
        assert_eq!(styles.known_styles, MAX_KNOWN_STYLES);
        given.push(styles.style_at(&mut model, 9, 2).unwrap());
        assert_eq!((styles.known_styles, styles.by_styles.len()), (2, 1));
        for row in 1..=9 {
            let style = styles.style_at(&mut model, row, 2).unwrap();
            assert_eq!(style, given[row as usize - 1]);
            let format = model.workbook.styles.get_style(style).unwrap().num_fmt;
            assert_eq!(format, format!("0.{}", "0".repeat(row as usize)));
        }
    }
}
