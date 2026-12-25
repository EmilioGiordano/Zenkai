use std::collections::HashMap;

use zenkai_types::{CellPos, CellStyle, ColIdx, RowIdx, SheetId};

use crate::error::EngineError;
use crate::workbook::{Workbook, col_i32, row_i32};

const DEFAULT_STYLE: i32 = 0;

impl Workbook {
    // The styles `blanks`, cells of the sheet that hold nothing, take from their row or column
    // or share an edge with; the rest are left out. Each combination is resolved once, so a
    // screen of formatted columns does not cost five styles a cell.
    pub fn line_styles(
        &self,
        sheet: SheetId,
        blanks: &[CellPos],
    ) -> Result<Vec<(CellPos, CellStyle)>, EngineError> {
        if !self.model.sheet_has_line_styles(sheet) {
            return Ok(Vec::new());
        }
        let worksheet = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let rows = 1..=row_i32(RowIdx::LAST);
        let cols = 1..=col_i32(ColIdx::LAST);
        let mut resolved: HashMap<[Option<i32>; 5], CellStyle> = HashMap::new();
        let mut styles = Vec::new();
        for &pos in blanks {
            let (row, col) = (row_i32(pos.row), col_i32(pos.col));
            // Its own and the four around it, whose borders show on the shared edges.
            let around = [
                (row, col),
                (row - 1, col),
                (row + 1, col),
                (row, col - 1),
                (row, col + 1),
            ]
            .map(|(row, col)| {
                (rows.contains(&row) && cols.contains(&col)).then(|| worksheet.get_style(row, col))
            });
            if around.iter().flatten().all(|&style| style == DEFAULT_STYLE) {
                continue;
            }
            let style = match resolved.get(&around) {
                Some(style) => style.clone(),
                None => {
                    let style = self
                        .model
                        .get_cell_style(sheet.0, row, col)
                        .map_err(|reason| EngineError::UnreadableStyle { pos, reason })?;
                    let style = self.style_view(&style);
                    resolved.insert(around, style.clone());
                    style
                }
            };
            styles.push((pos, style));
        }
        Ok(styles)
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{BorderPreset, Range, Rgb, StyleChange};

    use super::*;
    use crate::workbook::Engine;

    const SHEET: SheetId = SheetId(0);

    fn formatted() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let changes = [
            ("C1:C1048576", StyleChange::Fill(Some(Rgb(0xFF_FF_00)))),
            ("E1:E1048576", StyleChange::Borders(BorderPreset::All)),
            ("A6:XFD6", StyleChange::Fill(Some(Rgb(0x00_FF_00)))),
            ("A8:XFD8", StyleChange::Borders(BorderPreset::All)),
            ("XFD1:XFD1048576", StyleChange::Borders(BorderPreset::All)),
        ];
        for (range, change) in changes {
            book.apply_style(SHEET, Range::parse_a1(range).unwrap(), change)
                .unwrap();
        }
        book
    }

    #[test]
    fn line_styles_are_the_shown_styles_of_every_cell_that_has_one() {
        let book = formatted();
        let plain = book
            .shown_style(SHEET, CellPos::parse_a1("AA50").unwrap())
            .unwrap();
        for area in ["A1:H12", "XFA1:XFD12", "A1048570:H1048576"] {
            let blanks: Vec<CellPos> = Range::parse_a1(area).unwrap().positions().collect();
            let styles: HashMap<CellPos, CellStyle> = book
                .line_styles(SHEET, &blanks)
                .unwrap()
                .into_iter()
                .collect();
            for pos in blanks {
                let shown = book.shown_style(SHEET, pos).unwrap();
                assert_eq!(styles.get(&pos).unwrap_or(&plain), &shown, "{pos}");
            }
        }
    }

    #[test]
    fn line_styles_follow_a_column_formatted_cleared_and_undone() {
        let mut book = Workbook::new_empty().unwrap();
        let blanks: Vec<CellPos> = Range::parse_a1("A3:D9").unwrap().positions().collect();
        let count = |book: &Workbook| book.line_styles(SHEET, &blanks).unwrap().len();
        let column = Range::parse_a1("B1:B1048576").unwrap();
        let cell = Range::parse_a1("B2").unwrap();
        book.apply_style(SHEET, cell, StyleChange::Bold(true))
            .unwrap();
        assert_eq!(count(&book), 0);
        let fill = StyleChange::Fill(Some(Rgb(0xFF_FF_00)));
        book.apply_style(SHEET, column, fill).unwrap();
        // The column and the two beside it, which share its edges.
        assert_eq!(count(&book), 21);
        book.undo().unwrap();
        assert_eq!(count(&book), 0);
        book.redo().unwrap();
        assert_eq!(count(&book), 21);
        book.clear_formats(SHEET, column).unwrap();
        assert_eq!(count(&book), 0);
    }
}
